//! GitHub Stars extension: the star count of the project's GitHub repository in the status bar.
//!
//! Everything here runs only while the extension is installed and enabled. The repository is
//! read from the local Git remotes (no network); `gh api` runs only while the badge is shown,
//! on the background executor, one request at a time. Hiding the badge drops the timer and
//! cancels the running request. [`StarTracker`] decides when a refresh is due.

mod badge;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use creso_git::GitRepo;
use creso_github::stars::{FetchTicket, GithubRepo, StarTracker, StarsFailure, select_repository};
use creso_github::{CancelToken, GhCli};
use gpui_kit::{Context, Task};

pub(crate) use badge::StarsBadge;

use super::CresoWorkspace;

/// Badge state of one window.
#[derive(Default)]
pub(crate) struct GithubStars {
    tracker: StarTracker,
    /// Git root whose remotes were read; `None` while the extension is off or outside Git.
    resolved_for: Option<PathBuf>,
    /// Bumped for every new project or reset, so late replies of the old one are dropped.
    epoch: u64,
    resolve: Option<Task<()>>,
    fetch: Option<(Task<()>, CancelToken)>,
    timer: Option<Task<()>>,
}

impl GithubStars {
    /// Drops the timer and cancels the running request (its process is killed).
    fn stop_work(&mut self) {
        self.timer = None;
        if let Some((_task, cancel)) = self.fetch.take() {
            cancel.cancel();
        }
    }

    /// Forgets the repository, e.g. while Git is discovered for another project.
    fn reset(&mut self) {
        self.stop_work();
        self.resolve = None;
        self.resolved_for = None;
        self.epoch = self.epoch.wrapping_add(1);
        self.tracker.set_repo(None);
        self.tracker.set_visible(false);
    }
}

/// What a background refresh found.
enum Outcome {
    /// The remotes now point at another repository (or none): nothing was fetched.
    Moved(Option<GithubRepo>),
    /// The star count, or why it could not be read; `None` when cancelled.
    Fetched(Option<Result<u64, StarsFailure>>),
}

/// Reads the project's GitHub repository from its remotes. Blocking: background only.
fn read_repository(repo: &GitRepo) -> Option<GithubRepo> {
    repo.remote_settings()
        .ok()
        .and_then(|settings| select_repository(&settings))
}

/// Re-reads the remotes, then the count. Blocking: background only.
fn refresh(git: &GitRepo, ticket: &FetchTicket, cancel: CancelToken) -> Outcome {
    let current = read_repository(git);
    if current.as_ref() != Some(&ticket.repo) {
        return Outcome::Moved(current);
    }
    // `gh api` needs no repository directory, so this also works for projects on SSH hosts.
    let Some(binary) = creso_github::cli::resolve_gh() else {
        return Outcome::Fetched(Some(Err(StarsFailure::MissingGh)));
    };
    let cli = GhCli::new(binary, None).with_cancel(cancel);
    Outcome::Fetched(match cli.star_count(&ticket.repo) {
        Ok(stars) => Some(Ok(stars)),
        Err(error) => StarsFailure::classify(&error).map(Err),
    })
}

/// Called while Git is discovered for a (new) project: the old badge disappears at once.
pub(super) fn forget_repository(ws: &mut CresoWorkspace) {
    ws.extensions.github_stars.reset();
}

/// Whether the project shows the GitHub Stars entry (extension on, GitHub repository found).
fn eligible(ws: &CresoWorkspace) -> bool {
    let state = &ws.extensions.github_stars;
    state.tracker.repo().is_some()
        && state.resolved_for.is_some()
        && state.resolved_for.as_deref() == ws.git.repo.as_ref().map(GitRepo::root)
}

/// Whether the user hid the badge for the open project.
fn hidden_here(ws: &CresoWorkspace) -> bool {
    ws.explorer.root_path().is_some_and(|root| {
        ws.config
            .github_stars_hidden
            .contains(&badge::project_key(root))
    })
}

/// Brings the badge in line with the extension, the project, and the user's choice. Call after
/// the extension inventory, the Git repository, or the per-project choice changed.
pub(super) fn sync(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let before = badge(ws);
    let git = ws
        .extensions
        .github_stars_installed()
        .then(|| ws.git.repo.clone())
        .flatten();
    let root = git.as_ref().map(|repo| repo.root().to_path_buf());
    if root != ws.extensions.github_stars.resolved_for {
        ws.extensions.github_stars.reset();
        if let Some(git) = git {
            resolve(ws, git, cx);
        }
    }
    let visible = eligible(ws) && !hidden_here(ws);
    let state = &mut ws.extensions.github_stars;
    if !visible {
        state.tracker.set_visible(false);
        state.stop_work();
    } else if !state.tracker.is_visible() {
        state.tracker.set_visible(true);
    }
    schedule(ws, cx);
    if badge(ws) != before {
        cx.notify();
    }
}

/// Reads the remotes of `git` in the background, then shows or hides the badge.
fn resolve(ws: &mut CresoWorkspace, git: GitRepo, cx: &Context<'_, CresoWorkspace>) {
    let state = &mut ws.extensions.github_stars;
    state.resolved_for = Some(git.root().to_path_buf());
    let epoch = state.epoch;
    state.resolve = Some(cx.spawn(async move |this, cx| {
        let repo = cx
            .background_executor()
            .spawn(async move { read_repository(&git) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            let state = &mut ws.extensions.github_stars;
            if state.epoch != epoch {
                return;
            }
            state.resolve = None;
            state.tracker.set_repo(repo);
            sync(ws, cx);
            // The menu entry depends on the repository even while the badge is hidden.
            cx.notify();
        });
    }));
}

/// Starts a due refresh, or arms one timer for the next one. No timer while hidden.
fn schedule(ws: &mut CresoWorkspace, cx: &Context<'_, CresoWorkspace>) {
    let now = Instant::now();
    let git = ws.git.repo.clone();
    let state = &mut ws.extensions.github_stars;
    if state.fetch.is_some() {
        return;
    }
    let epoch = state.epoch;
    if let Some(git) = git
        && let Some(ticket) = state.tracker.start(now)
    {
        state.timer = None;
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let task = cx.spawn(async move |this, cx| {
            let id = ticket.id;
            let outcome = cx
                .background_executor()
                .spawn(async move { refresh(&git, &ticket, token) })
                .await;
            let _ = this.update(cx, |ws, cx| finish(ws, epoch, id, outcome, cx));
        });
        state.fetch = Some((task, cancel));
        return;
    }
    state.timer = state.tracker.next_due_in(now).map(|wait| {
        // Wake slightly after the due time so the check never lands a hair too early.
        let wait = wait + Duration::from_millis(50);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |ws, cx| {
                if ws.extensions.github_stars.epoch == epoch {
                    ws.extensions.github_stars.timer = None;
                    schedule(ws, cx);
                }
            });
        })
    });
}

fn finish(
    ws: &mut CresoWorkspace,
    epoch: u64,
    id: u64,
    outcome: Outcome,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let state = &mut ws.extensions.github_stars;
    if state.epoch != epoch {
        return;
    }
    let before = badge(ws);
    let state = &mut ws.extensions.github_stars;
    state.fetch = None;
    match outcome {
        Outcome::Moved(repo) => {
            state.tracker.set_repo(repo);
            sync(ws, cx);
            cx.notify();
            return;
        }
        Outcome::Fetched(Some(result)) => {
            state.tracker.finish(id, result, Instant::now());
        }
        // Cancelled: the request was already dropped when the badge was hidden.
        Outcome::Fetched(None) => {}
    }
    schedule(ws, cx);
    if badge(ws) != before {
        cx.notify();
    }
}

/// The badge for the status bar; `None` when it is not shown.
pub(super) fn badge(ws: &CresoWorkspace) -> Option<StarsBadge> {
    let state = &ws.extensions.github_stars;
    if !state.tracker.is_visible() || !eligible(ws) {
        return None;
    }
    let repo = state.tracker.repo()?;
    Some(StarsBadge::new(repo, state.tracker.display()?))
}

/// The status bar menu entry: `Some(checked)` in a GitHub project with the extension on.
pub(super) fn menu_entry(ws: &CresoWorkspace) -> Option<bool> {
    eligible(ws).then(|| !hidden_here(ws))
}

/// Shows or hides the badge for the open project only, and remembers the choice.
pub(super) fn toggle_for_project(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    let Some(key) = ws.explorer.root_path().map(badge::project_key) else {
        return;
    };
    let hidden = &mut ws.config.github_stars_hidden;
    if !hidden.remove(&key) {
        hidden.insert(key);
    }
    ws.persist_config_async(cx);
    sync(ws, cx);
    cx.notify();
}
