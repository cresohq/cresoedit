//! The file watcher of the project a window shows.
//!
//! On Linux every folder is registered on its own, which takes seconds in a project with a large
//! build folder. So the window does not wait for the watcher: it shows the project, and once the
//! watcher runs, everything is compared once with what changed in the meantime.

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_kit::{Context, Task, Timer, Window};
use creso_projects::{ProjectError, ProjectWatcher};
use futures_util::future::{Either, select};
use tracing::warn;

use super::{WATCHER_POLL_INTERVAL, disk_reload};
use crate::workspace::{CresoWorkspace, git_ops, quick_open_index};

/// A watcher that runs this soon is waited for, so that a small project is read only once.
const SOON: Duration = Duration::from_millis(50);

type Started = Result<ProjectWatcher, ProjectError>;

/// A watcher that is being started.
pub(super) struct Starting {
    watcher: Task<Started>,
    soon: Timer,
}

/// The watcher of a project that is open now.
pub(super) enum NewWatcher {
    Runs(Started),
    Starts(Task<Started>),
}

/// Starts to watch the project at `root`, off the UI thread.
pub(super) fn start(root: PathBuf, cx: &Context<'_, CresoWorkspace>) -> Starting {
    #[cfg(test)]
    let held = hooks::held(cx);
    let executor = cx.background_executor();
    Starting {
        watcher: executor.spawn(async move {
            #[cfg(test)]
            hooks::wait(held).await;
            ProjectWatcher::start(&root)
        }),
        soon: executor.timer(SOON),
    }
}

impl Starting {
    /// Waits for the watcher, but not longer than [`SOON`] after its start.
    pub(super) async fn soon(self) -> NewWatcher {
        match select(self.watcher, self.soon).await {
            Either::Left((started, _)) => NewWatcher::Runs(started),
            Either::Right(((), watcher)) => NewWatcher::Starts(watcher),
        }
    }
}

/// Follows the changes in the project at `root`, which the window shows now.
pub(super) fn install(
    ws: &mut CresoWorkspace,
    watcher: NewWatcher,
    root: &Path,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    ws.explorer.watcher = None;
    drop(ws.explorer.watcher_task.take());
    // The project loop below probes tabs outside the project from now on.
    drop(ws.explorer.projectless_probe_task.take());
    ws.explorer.history_recording = None;
    ws.explorer.external_open_probe.reset();
    ws.explorer.canonical_paths.clear();
    ws.explorer.editorconfig.forget_files();

    let late = match watcher {
        NewWatcher::Runs(started) => {
            if !attach(ws, started, root, cx) {
                return;
            }
            None
        }
        NewWatcher::Starts(watcher) => Some((watcher, root.to_path_buf())),
    };
    // Leaving the project drops this task, and with it a watcher that still starts.
    ws.explorer.watcher_task = Some(cx.spawn_in(window, async move |this, cx| {
        if let Some((watcher, root)) = late {
            let started = watcher.await.inspect(ProjectWatcher::expect_missed_changes);
            let attached = this.update_in(cx, |ws, _, cx| {
                let attached = attach(ws, started, &root, cx);
                if !attached {
                    // The task ends by itself.
                    if let Some(task) = ws.explorer.watcher_task.take() {
                        task.detach();
                    }
                    cx.notify();
                }
                attached
            });
            if !matches!(attached, Ok(true)) {
                return;
            }
        }
        // Survives ticks skipped while Git is busy so external edits are never dropped.
        let mut pending_external = false;
        loop {
            cx.background_executor().timer(WATCHER_POLL_INTERVAL).await;
            // Tabs outside the project watch: `stat` off the UI thread (mounts can block).
            let Ok(job) = this.update(cx, |ws, _| ws.prepare_external_open_probe()) else {
                break;
            };
            if let Some(job) = job {
                let changed = cx.background_executor().spawn(async { job.run() }).await;
                pending_external |= !changed.is_empty();
            }
            let external_dirty = pending_external;
            let consumed = this.update_in(cx, |ws, window, cx| {
                take_changes(ws, external_dirty, window, cx)
            });
            match consumed {
                Err(_) => break,
                Ok(true) => pending_external = false,
                Ok(false) => {}
            }
        }
    }));
}

/// Shows what the watcher saw since the last call, and with `external_dirty` what changed in tabs
/// outside the project. `false` while Git is busy: nothing was taken then.
fn take_changes(
    ws: &mut CresoWorkspace,
    external_dirty: bool,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    if ws.git_repo_is_busy(cx) {
        return false;
    }
    let Some(watcher) = &ws.explorer.watcher else {
        return false;
    };
    let dirty = watcher.take_dirty();
    let changes = watcher.take_explorer_changes();
    let changed_paths = watcher.take_changed_paths();
    ws.git.file_changes.add_watched(&changed_paths);
    let docs_dirty = dirty || external_dirty;
    // `git init` / `git clone` touch `.git` (skipped by the dirty flag). Only
    // rediscover with no repo and no discovery in flight (it clears `git_repo`).
    let needs_git_rediscovery =
        ws.git.discover_epoch == 0 && changes.needs_git_rediscovery(ws.git.repo.is_some());
    if docs_dirty {
        disk_reload::reload_open_documents(ws, &changed_paths, dirty, external_dirty, window, cx);
        ws.refresh_active_diff_async(window, cx);
    }
    if needs_git_rediscovery {
        if let Some(root) = ws.explorer.tree.as_ref().map(|tree| tree.root_path.clone()) {
            ws.discover_and_refresh_git(&root, window, cx);
        }
    } else if dirty {
        // Explorer/index/git refresh stay tied to in-project FS events.
        git_ops::refresh_after_file_change(ws, window, cx);
    }
    quick_open_index::apply_changes(ws, &changes, cx);
    ws.editorconfig_paths_changed(&changed_paths, window, cx);
    if !changed_paths.is_empty() {
        ws.explorer
            .snippets
            .borrow_mut()
            .note_changes(&changed_paths);
        ws.queue_symbol_index_changes(&changed_paths, cx);
    } else if dirty || changes.affects_quick_open() {
        ws.queue_symbol_index(cx);
    }
    if !changes.is_empty() {
        ws.redraw_if_files_changed(cx, |ws, cx| {
            ws.refresh_explorer(Some(&changes), cx);
        });
    }
    true
}

/// Uses the watcher that was started for the project at `root`, or says why there is none.
fn attach(
    ws: &mut CresoWorkspace,
    started: Started,
    root: &Path,
    cx: &Context<'_, CresoWorkspace>,
) -> bool {
    match started {
        Ok(watcher) => {
            ws.explorer.watcher = Some(watcher);
            ws.sync_local_history_recording(false, cx);
            return true;
        }
        Err(ProjectError::RemoteWatchUnavailable(reason)) => {
            ws.set_info(tr!(
                "workspace.project.outside_changes_are_not_watched",
                reason
            ));
        }
        Err(err) => {
            warn!(path = %root.display(), ?err, "Failed to start filesystem watcher");
            ws.set_error(crate::user_error::user_message(
                crate::user_error::ErrorDomain::Project,
                tr!("workspace.project.file_watcher_unavailable", err),
            ));
        }
    }
    false
}

/// Holds back watchers for the scenario `late_watcher`.
#[cfg(test)]
pub(crate) mod hooks {
    use async_channel::Receiver;
    use creso_kit::{App, Global};

    use crate::workspace::CresoWorkspace;

    /// While this is set, a watcher starts only once the channel is closed.
    pub(crate) struct HeldWatchers(pub(crate) Receiver<()>);

    impl Global for HeldWatchers {}

    pub(super) fn held(cx: &App) -> Option<Receiver<()>> {
        cx.try_global::<HeldWatchers>().map(|held| held.0.clone())
    }

    pub(super) async fn wait(held: Option<Receiver<()>>) {
        if let Some(held) = held {
            let closed = held.recv().await;
            assert!(closed.is_err(), "nothing is sent");
        }
    }

    pub(crate) const fn is_watched(ws: &CresoWorkspace) -> bool {
        ws.explorer.watcher.is_some()
    }
}
