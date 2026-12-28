//! Git refreshes after files were written. Autosave writes after every edit, so refreshes during
//! steady typing are spaced out, and they tell Git which files changed: comparing all files of a
//! large project takes much longer.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use creso_kit::{Context, Task, Window};
use creso_projects::ChangedPaths;

use crate::workspace::CresoWorkspace;
use crate::workspace::git_queue::GitRefreshScope;

/// Shortest time between two refreshes for written files.
const MIN_INTERVAL: Duration = Duration::from_millis(500);

/// How long after a refresh for single files everything is compared once, for changes that the
/// file watcher does not report.
const FULL_REFRESH_AFTER: Duration = Duration::from_secs(30);

/// When the last refresh for written files started, the one that waits for its turn, and the
/// files it is for.
#[derive(Debug, Default)]
pub(crate) struct FileChangeRefresh {
    started: Option<Instant>,
    waiting: Option<Task<()>>,
    files: ChangedFiles,
    /// Compares everything after [`FULL_REFRESH_AFTER`].
    full_refresh: Option<Task<()>>,
}

impl FileChangeRefresh {
    /// Adds a file that was saved.
    pub(crate) fn add(&mut self, path: &Path) {
        self.files.paths.insert(path.to_path_buf());
    }

    /// Adds what the file watcher saw.
    pub(crate) fn add_watched(&mut self, changed: &ChangedPaths) {
        self.files.unknown |= changed.needs_rescan();
        let paths = changed.paths().iter().chain(changed.skipped_folders());
        self.files.paths.extend(paths.cloned());
    }
}

/// The files written since the last refresh for written files.
#[derive(Debug, Default)]
struct ChangedFiles {
    paths: BTreeSet<PathBuf>,
    /// Other files may have changed too.
    unknown: bool,
}

impl ChangedFiles {
    /// What to refresh for these files, which starts a new collection.
    fn take_scope(&mut self) -> GitRefreshScope {
        let Self { paths, unknown } = std::mem::take(self);
        if unknown || paths.is_empty() {
            GitRefreshScope::Full
        } else {
            GitRefreshScope::Files(paths)
        }
    }

    /// The same for the regular check, which also runs when no file is known to have changed.
    fn take_regular_scope(&mut self) -> GitRefreshScope {
        if self.unknown || !self.paths.is_empty() {
            self.take_scope()
        } else {
            GitRefreshScope::Files(BTreeSet::new())
        }
    }
}

/// How long a refresh requested at `now` has to wait after the last one.
fn wait(started: Option<Instant>, now: Instant) -> Option<Duration> {
    let elapsed = now.saturating_duration_since(started?);
    MIN_INTERVAL
        .checked_sub(elapsed)
        .filter(|wait| !wait.is_zero())
}

/// The regular check for what other programs changed. The file watcher reports changed files, so
/// this mostly looks for a new index or commit, and at folders the watcher skips.
pub(super) fn refresh_regularly(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let state = &mut ws.git.file_changes;
    if state.waiting.is_some() {
        // A refresh for written files is about to start and does the same.
        return;
    }
    let scope = state.files.take_regular_scope();
    request(ws, scope, window, cx);
}

/// Refreshes Git after the added files were written: at once after a pause, otherwise together
/// with later writes when [`MIN_INTERVAL`] is over.
pub(crate) fn refresh_after_file_change(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let state = &mut ws.git.file_changes;
    if state.waiting.is_some() {
        return;
    }
    // The clock of the timer below, which does not follow real time in tests.
    let now = cx.background_executor().now();
    let Some(wait) = wait(state.started, now) else {
        refresh(ws, window, cx);
        return;
    };
    state.waiting = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(wait).await;
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.git.file_changes.waiting = None;
            refresh(ws, window, cx);
        });
    }));
}

fn refresh(ws: &mut CresoWorkspace, window: &Window, cx: &Context<'_, CresoWorkspace>) {
    let state = &mut ws.git.file_changes;
    state.started = Some(cx.background_executor().now());
    let scope = state.files.take_scope();
    if matches!(scope, GitRefreshScope::Files(_)) && state.full_refresh.is_none() {
        state.full_refresh = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(FULL_REFRESH_AFTER).await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.git.file_changes.full_refresh = None;
                ws.refresh_git_async(window, cx);
            });
        }));
    }
    request(ws, scope, window, cx);
}

fn request(
    ws: &mut CresoWorkspace,
    scope: GitRefreshScope,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    // Without a repository this looks for one, and its first status may miss these files.
    ws.git.file_changes.files.unknown = ws.git.repo.is_none();
    ws.request_git_refresh(scope, window, cx);
}

/// The folder whose changes the file watcher reports; `None` when nothing is watched.
pub(super) fn watched_root(ws: &CresoWorkspace) -> Option<PathBuf> {
    ws.explorer.watcher.as_ref()?;
    ws.explorer.root_path().map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_files_are_refreshed_on_their_own() {
        let mut state = FileChangeRefresh::default();
        assert_eq!(state.files.take_scope(), GitRefreshScope::Full);
        let (a, b) = (PathBuf::from("/p/a"), PathBuf::from("/p/b"));
        state.add(&a);
        state.add_watched(&ChangedPaths::from_paths([a.clone(), b.clone()]));
        let both = GitRefreshScope::Files(BTreeSet::from([a.clone(), b]));
        assert_eq!(state.files.take_scope(), both);
        state.add(&a);
        state.files.unknown = true;
        assert_eq!(state.files.take_scope(), GitRefreshScope::Full);
        state.add(&a);
        let one = GitRefreshScope::Files(BTreeSet::from([a]));
        assert_eq!(state.files.take_scope(), one);
        let none = GitRefreshScope::Files(BTreeSet::new());
        assert_eq!(state.files.take_regular_scope(), none);
        state.files.unknown = true;
        assert_eq!(state.files.take_regular_scope(), GitRefreshScope::Full);
        assert_eq!(state.files.take_regular_scope(), none);
    }

    #[test]
    fn only_refreshes_in_quick_succession_wait() {
        let start = Instant::now();
        assert_eq!(wait(None, start), None);
        let soon = start + Duration::from_millis(120);
        assert_eq!(wait(Some(start), soon), Some(Duration::from_millis(380)));
        assert_eq!(wait(Some(start), start + MIN_INTERVAL), None);
        assert_eq!(wait(Some(soon), start), Some(MIN_INTERVAL));
    }
}
