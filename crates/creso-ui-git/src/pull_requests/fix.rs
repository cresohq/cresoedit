//! "Fix and merge with agent": after a failed merge, an agent chat works in a worktree with a
//! copy of the PR branch (outside the user's checkout), resolves what blocks the merge, pushes,
//! and merges. The worktree is removed only after that specific PR is confirmed closed or merged,
//! and only while clean and unused.

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use creso_agents::ProviderId;
use creso_git::GitRepo;
use creso_github::pr::OPEN_PR_LIST_LIMIT;
use creso_github::{FixMerge, GhCli, PullRequestState, fix_merge_prompt};
use creso_kit::{App, Context, WeakEntity, Window};
use creso_pilot::PilotStore;

use super::host::{PullRequestChat, PullRequestHost};
use super::model::{ActionKind, ActionToken, PrKey};
use super::view::PullRequestsView;

const REMOTE: &str = "origin";

/// Outcome of attempting to remove a single PR fix worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoveWorktreeOutcome {
    /// No worktree directory exists for this PR.
    Missing,
    /// Preserved because an active agent session is using this worktree.
    SkippedInUse,
    /// Preserved because the worktree has uncommitted or untracked changes (or cannot be inspected).
    SkippedDirty,
    /// Preserved because Git refused to remove the worktree.
    RemoveFailed,
    /// Git removed the worktree cleanly, keeping any unmerged branch.
    Removed,
}

/// Local branch the fix worktree uses for PR `number`.
pub(crate) fn fix_branch(number: u64) -> String {
    format!("creso/pr-{number}")
}

/// PR number of a fix worktree folder (`pr-<number>`).
pub(crate) fn pr_number_of_dir(name: &str) -> Option<u64> {
    name.strip_prefix("pr-")?.parse().ok()
}

/// `true` when `path` (or a subdirectory inside it) is used by an active agent session.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn is_in_use(path: &Path, in_use: &HashSet<PathBuf>) -> bool {
    if in_use.is_empty() {
        return false;
    }
    if in_use
        .iter()
        .any(|used| used == path || used.starts_with(path))
    {
        return true;
    }
    let Ok(canonical_path) = fs::canonicalize(path) else {
        return false;
    };
    in_use.iter().any(|used| {
        used == &canonical_path
            || used.starts_with(&canonical_path)
            || fs::canonicalize(used)
                .is_ok_and(|canon| canon == canonical_path || canon.starts_with(&canonical_path))
    })
}

/// `true` when `path` has uncommitted/untracked changes, an in-progress merge/rebase, or cannot
/// be verified as a clean Git worktree rooted at `path`.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn worktree_is_dirty(path: &Path) -> bool {
    if !path.join(".git").exists() {
        return true;
    }
    let Ok(wt) = GitRepo::discover(path) else {
        return true;
    };
    let same_root = match (fs::canonicalize(path), fs::canonicalize(wt.root())) {
        (Ok(a), Ok(b)) => a == b,
        _ => wt.root() == path,
    };
    if !same_root {
        return true;
    }
    let Ok(summary) = wt.status() else {
        return true;
    };
    !summary.staged.is_empty()
        || !summary.unstaged.is_empty()
        || !summary.untracked.is_empty()
        || !summary.conflicted.is_empty()
        || summary.in_merge
        || summary.in_rebase
}

/// Creates (or recreates) the fix worktree for a PR from `origin/<head>`.
///
/// Refuses to overwrite an existing worktree with uncommitted changes or when Git cannot remove
/// it cleanly.
///
/// # Errors
///
/// Returns an error if the repository cannot be opened, the branch cannot be fetched,
/// an existing worktree has uncommitted changes or cannot be removed, or the fix worktree
/// cannot be created.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub fn prepare_worktree(
    project: &Path,
    dir: &Path,
    number: u64,
    head: &str,
) -> Result<PathBuf, String> {
    let repo = GitRepo::discover(project).map_err(|err| err.to_string())?;
    repo.fetch_branch(REMOTE, head)
        .map_err(|err| tr!("git.fix.could_not_fetch", head, err))?;
    let path = dir.join(format!("pr-{number}"));
    if path.exists() {
        if worktree_is_dirty(&path) {
            return Err(tr!(
                "git.fix.fix_worktree_for_pr_has_uncommitted",
                number,
                path = path.display()
            ));
        }
        repo.remove_clean_worktree(&path)
            .map_err(|err| tr!("git.fix.could_not_remove_existing_worktree", err))?;
        if path.exists() {
            return Err(tr!(
                "git.fix.existing_fix_worktree_could_not_be",
                path = path.display()
            ));
        }
    }
    fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    repo.add_worktree(&path, &fix_branch(number), &format!("{REMOTE}/{head}"))
        .map_err(|err| tr!("git.fix.could_not_create_the_worktree", err))?;
    Ok(path)
}

/// Removes the fix worktree for one PR that has already been confirmed closed or merged.
///
/// Preserves the directory and its branch when the worktree is in use, dirty, or Git refuses to
/// remove it.
pub(crate) fn remove_fix_worktree(
    project: &Path,
    number: u64,
    in_use: &HashSet<PathBuf>,
) -> RemoveWorktreeOutcome {
    let dir = PilotStore::for_project(project).pr_worktrees_dir();
    remove_fix_worktree_in_dir(project, &dir, number, in_use)
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn remove_fix_worktree_in_dir(
    project: &Path,
    dir: &Path,
    number: u64,
    in_use: &HashSet<PathBuf>,
) -> RemoveWorktreeOutcome {
    let path = dir.join(format!("pr-{number}"));
    if !path.exists() {
        return RemoveWorktreeOutcome::Missing;
    }
    if is_in_use(&path, in_use) {
        return RemoveWorktreeOutcome::SkippedInUse;
    }
    if worktree_is_dirty(&path) {
        return RemoveWorktreeOutcome::SkippedDirty;
    }
    let repo = match GitRepo::discover(project) {
        Ok(repo) => repo,
        Err(err) => {
            tracing::warn!(pr = number, %err, "Could not remove PR fix worktree");
            return RemoveWorktreeOutcome::RemoveFailed;
        }
    };
    if let Err(err) = repo.remove_clean_worktree(&path) {
        tracing::warn!(
            pr = number,
            path = %path.display(),
            %err,
            "Could not remove PR fix worktree; preserving directory and branch"
        );
        return RemoveWorktreeOutcome::RemoveFailed;
    }
    if path.exists() {
        tracing::warn!(
            pr = number,
            path = %path.display(),
            "PR fix worktree still exists after git removal; preserving directory and branch"
        );
        return RemoveWorktreeOutcome::RemoveFailed;
    }
    if let Err(err) = repo.delete_branch(&fix_branch(number), false) {
        tracing::debug!(
            pr = number,
            branch = %fix_branch(number),
            %err,
            "Removed PR fix worktree but could not delete its local branch"
        );
    }
    RemoveWorktreeOutcome::Removed
}

/// Removes fix worktrees for PRs that are individually confirmed closed or merged.
///
/// Absence from `open` is never enough on its own: truncated lists (`open.len() >=
/// OPEN_PR_LIST_LIMIT`) skip pruning altogether, and every candidate absent from a non-truncated
/// list must still pass `confirm_closed` plus in-use and dirty guards.
pub(crate) fn prune_fix_worktrees(
    project: &Path,
    open: &[u64],
    in_use: &HashSet<PathBuf>,
    confirm_closed: impl Fn(u64) -> bool,
) {
    let dir = PilotStore::for_project(project).pr_worktrees_dir();
    prune_fix_worktrees_in_dir(project, &dir, open, in_use, confirm_closed);
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(crate) fn prune_fix_worktrees_in_dir(
    project: &Path,
    dir: &Path,
    open: &[u64],
    in_use: &HashSet<PathBuf>,
    confirm_closed: impl Fn(u64) -> bool,
) {
    if open.len() >= OPEN_PR_LIST_LIMIT {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = pr_number_of_dir(&name) else {
            continue;
        };
        if open.contains(&number) {
            continue;
        }
        let path = entry.path();
        if is_in_use(&path, in_use) || worktree_is_dirty(&path) {
            continue;
        }
        if !confirm_closed(number) {
            continue;
        }
        let _ = remove_fix_worktree_in_dir(project, dir, number, in_use);
    }
}

struct FixChatLaunch {
    token: ActionToken,
    provider: ProviderId,
    path: PathBuf,
    prompt: String,
    gh: GhCli,
}

impl PullRequestsView {
    /// Starts an agent chat that fixes the failed merge of the selected PR and merges it.
    pub(super) fn fix_merge_with_agent(
        &mut self,
        provider: ProviderId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(gh), Some(pr), Some(notice)) = (
            self.gh(),
            self.model.selected_summary().cloned(),
            self.model
                .selected_notice()
                .filter(|notice| notice.failed_merge)
                .cloned(),
        ) else {
            return;
        };
        let Some(token) = self.model.begin_action(
            tr!("git.fix.preparing_a_worktree_for_the_agent"),
            ActionKind::FixWorktree,
            None,
        ) else {
            return;
        };
        let prompt = fix_merge_prompt(&FixMerge {
            number: pr.number,
            title: &pr.title,
            head: &pr.head,
            base: &pr.base,
            merge_flag: self.model.merge_method.flag(),
            delete_branch: self.model.delete_branch,
            error: &notice.text,
        });
        let project = token.target.project.clone();
        let dir = PilotStore::for_project(&project).pr_worktrees_dir();
        let (number, head) = (pr.number, pr.head);
        let in_use = self.host.active_worktrees(&project, cx);
        let task = cx.background_executor().spawn(async move {
            if is_in_use(&dir.join(format!("pr-{number}")), &in_use) {
                return Err(tr!("git.fix.an_agent_is_already_working_on", number));
            }
            prepare_worktree(&project, &dir, number, &head)
        });
        cx.spawn_in(window, async move |this, cx| {
            let prepared = task.await;
            let _ = this.update_in(cx, |view, window, cx| match prepared {
                Ok(path) => view.start_fix_chat(
                    FixChatLaunch {
                        token,
                        provider,
                        path,
                        prompt,
                        gh,
                    },
                    window,
                    cx,
                ),
                Err(err) => {
                    let completion = view.model.finish_action(&token, Err(err));
                    if completion.view_changed {
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn start_fix_chat(
        &mut self,
        launch: FixChatLaunch,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let target = launch.token.target.clone();
        let number = target.number;
        let view = cx.weak_entity();
        let handle = window.window_handle();
        let FixChatLaunch {
            token,
            provider,
            path,
            prompt,
            gh,
        } = launch;
        self.host.clone().start_chat(
            PullRequestChat {
                project: &target.project,
                worktree: Some(path),
                provider,
                prompt,
                title: tr!("git.fix.fix_and_merge_pr", number),
            },
            Box::new(move |started, cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.fix_chat_started((token, provider, gh), started, window, cx);
                    });
                });
            }),
            cx,
        );
    }

    fn fix_chat_started(
        &mut self,
        (token, provider, gh): (ActionToken, ProviderId, GhCli),
        started: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let target = token.target.clone();
        let number = target.number;
        let chat_id = match started {
            Ok(chat_id) => chat_id,
            Err(err) => {
                let completion = self.model.finish_action(&token, Err(err));
                if completion.view_changed {
                    cx.notify();
                }
                return;
            }
        };
        let view = cx.weak_entity();
        let host = self.host.clone();
        let turn_target = target.clone();
        self.host.watch_turn_end(
            &target.project,
            chat_id.clone(),
            Box::new(move |_, cx| after_fix_turn(gh, turn_target, host.as_ref(), view, cx)),
            cx,
        );
        let completion = self.model.finish_action(
            &token,
            Ok(tr!(
                "git.fix.is_fixing_and_merging_follow_it",
                provider = provider.display_name(),
                number
            )),
        );
        if self.project == target.project {
            self.host.show_chat(&chat_id, window, cx);
        }
        if completion.view_changed {
            cx.notify();
        }
    }
}

/// After the agent's turn: refresh the view and remove ONLY this PR's worktree once confirmed
/// closed or merged (never touching unrelated fix worktrees).
fn after_fix_turn(
    gh: GhCli,
    target: PrKey,
    host: &dyn PullRequestHost,
    view: WeakEntity<PullRequestsView>,
    cx: &App,
) {
    let mut in_use = host.active_worktrees(&target.project, cx);
    if let Some(view_entity) = view.upgrade() {
        let dir = PilotStore::for_project(&target.project).pr_worktrees_dir();
        for pr_num in view_entity
            .read(cx)
            .model
            .in_flight_fix_prs(&target.project)
        {
            in_use.insert(dir.join(format!("pr-{pr_num}")));
        }
    }
    let project = target.project.clone();
    let number = target.number;
    let task = cx.background_executor().spawn(async move {
        let state = gh
            .pr_state(number)
            .inspect_err(|err| tracing::warn!(pr = number, %err, "Could not read the PR state"))
            .ok();
        if matches!(
            state,
            Some(PullRequestState::Closed | PullRequestState::Merged)
        ) {
            let _ = remove_fix_worktree(&project, number, &in_use);
        }
        state
    });
    cx.spawn(async move |cx| {
        let state = task.await;
        let _ = view.update(cx, |view, cx| {
            if state == Some(PullRequestState::Merged)
                && view.model.set_notice_for(
                    &target,
                    Ok(tr!("git.fix.the_agent_merged", number = target.number)),
                )
            {
                cx.notify();
            }
            if view.project == target.project {
                view.refresh(cx);
            }
        });
    })
    .detach();
}
