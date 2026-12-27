//! Renames a project from the Projects sidebar together with its folder on disk.
//!
//! CresoEdit keeps chats, Local History, Creso Pilot data, environments, and settings under the
//! folder's path, so a rename moves them along. Open windows let go of the folder first
//! ([`folder_move::suspend_project`]) and open it again at its new path. A rename that would
//! interrupt an agent, Creso Pilot, a save, or a Git operation is refused.

mod data;
mod dialog;

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use creso_agents::AgentError;
use creso_core::FolderMove;
use creso_history::HistoryStore;
use creso_projects::ProjectError;
use creso_ui_shared::moving_folder;
use gpui_kit::{
    AnyWindowHandle, App, AsyncApp, BorrowAppContext as _, Context, Task, WeakEntity, Window,
};
use tracing::warn;

pub(crate) use dialog::{RenameProjectModal, open_rename_project, render_rename_project_card};

use crate::agent_registry::AgentRegistry;
use crate::app_state::{self, AppState, SharedAgentProfiles};
use crate::environments;
use crate::local_history::LocalHistory;
use crate::unsaved_backups::UnsavedBackups;
use crate::workspace::{CresoWorkspace, folder_move};
use creso_ui_pilot::activity;

/// How often a rename checks whether short background work is done.
const POLL: Duration = Duration::from_millis(100);
/// How many checks a rename waits at most (2 seconds).
const MAX_POLLS: u32 = 20;

/// Whether the rename also moved everything CresoEdit stores for the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Renamed {
    Completely,
    /// The folder has its new name, but some data stayed under the old one (see the log).
    DataLeftBehind,
}

/// An open window and its workspace.
struct ProjectWindow {
    handle: AnyWindowHandle,
    workspace: WeakEntity<CresoWorkspace>,
}

impl ProjectWindow {
    fn update<R>(
        &self,
        cx: &mut App,
        apply: impl FnOnce(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>) -> R,
    ) -> Option<R> {
        self.handle
            .update(cx, |_, window, cx| {
                self.workspace
                    .update(cx, |ws, cx| apply(ws, window, cx))
                    .ok()
            })
            .ok()
            .flatten()
    }

    /// Whether this window shows the project at `folder` or one inside it.
    fn shows(&self, folder: &Path, cx: &App) -> bool {
        self.workspace.upgrade().is_some_and(|ws| {
            ws.read(cx)
                .explorer
                .root_path()
                .is_some_and(|root| root.starts_with(folder))
        })
    }
}

fn windows(cx: &App) -> Vec<ProjectWindow> {
    cx.global::<AppState>()
        .windows
        .iter()
        .map(|tracked| ProjectWindow {
            handle: tracked.handle,
            workspace: tracked.workspace.clone(),
        })
        .collect()
}

/// Every project at or inside `folder` that is saved, open, or loaded. A project taken off the
/// list may still be open or have agents running.
fn projects_in(folder: &Path, cx: &App) -> Vec<PathBuf> {
    let mut roots = BTreeSet::from([folder.to_path_buf()]);
    roots.extend(app_state::project_store(cx).projects_within(folder));
    roots.extend(windows(cx).iter().filter_map(|window| {
        let workspace = window.workspace.upgrade()?;
        workspace
            .read(cx)
            .explorer
            .root_path()
            .map(Path::to_path_buf)
    }));
    if let Some(registry) = cx.try_global::<AgentRegistry>() {
        roots.extend(registry.workspaces.keys().cloned());
    }
    roots.extend(activity::loaded_projects(cx));
    roots.extend(environments::loaded_projects(cx).cloned());
    roots.retain(|root| root.starts_with(folder));
    roots.into_iter().collect()
}

/// Whether anything would be interrupted by moving `folder` with the projects `roots`.
fn is_busy(folder: &Path, roots: &[PathBuf], cx: &App) -> bool {
    let project_busy = roots.iter().any(|root| {
        !AgentRegistry::can_unload(root, cx)
            || !activity::can_unload(root, cx)
            || !environments::can_unload(root, cx)
    });
    project_busy
        || cx
            .global::<AppState>()
            .git_worktree_root
            .as_deref()
            .is_some_and(|root| root.starts_with(folder))
        || windows(cx).iter().any(|window| {
            window
                .workspace
                .upgrade()
                .is_some_and(|ws| folder_move::is_busy(ws.read(cx), folder, cx))
        })
}

/// A project that was loaded before the rename, also without a window: its planned messages and
/// routines have to continue.
struct LoadedProject {
    root: PathBuf,
    /// Whether its chats were loaded, and then whether it is pinned for the Remote Companion.
    agents: Option<bool>,
    routines: bool,
}

/// What was let go of before the folder is renamed.
struct Unloaded {
    projects: Vec<LoadedProject>,
    chats_saved: Vec<Task<Result<(), AgentError>>>,
    histories: Vec<Arc<HistoryStore>>,
}

/// Forgets everything loaded for the projects `roots`.
fn unload(roots: &[PathBuf], cx: &mut App) -> Unloaded {
    let mut unloaded = Unloaded {
        projects: Vec::new(),
        chats_saved: Vec::new(),
        histories: Vec::new(),
    };
    for root in roots {
        unloaded.projects.push(LoadedProject {
            root: root.clone(),
            agents: AgentRegistry::loaded_pin(root, cx),
            routines: activity::has_routines(root, cx),
        });
        activity::unload(root, cx);
        environments::forget(root, cx);
        unloaded.histories.extend(LocalHistory::forget(root, cx));
        unloaded
            .chats_saved
            .push(AgentRegistry::unload_workspace(root, cx));
    }
    unloaded
}

/// Ends the rename: the folder is at `folder` for good, so everything may use it again.
fn resume(folder: &Path, projects: Vec<LoadedProject>, cx: &mut App) {
    moving_folder::end(cx);
    resume_windows(folder, cx);
    for project in projects {
        if let Some(pinned) = project.agents {
            AgentRegistry::reload_workspace(project.root.clone(), pinned, cx);
        }
        if project.routines {
            activity::reload_routines(&project.root, cx);
        }
    }
    for window in windows(cx) {
        window.update(cx, |ws, window, cx| {
            folder_move::save_held_documents(ws, window, cx);
        });
    }
}

/// Renames the folder of the project at `from` to `name`.
///
/// # Errors
///
/// The message to show when nothing was renamed.
#[expect(
    clippy::future_not_send,
    reason = "awaited on the main thread by GPUI tasks that hold the non-Send AsyncApp"
)]
async fn rename(from: PathBuf, name: String, cx: &AsyncApp) -> Result<Renamed, String> {
    // Before anything is suspended, so a wrong name costs nothing.
    let (folder, new_name) = (from.clone(), name.clone());
    cx.background_executor()
        .spawn(async move { creso_projects::check_rename(&folder, &new_name) })
        .await
        .map_err(|err| error_text(&err))?;

    // Background work such as a Git refresh is over in a moment.
    for _ in 0..MAX_POLLS {
        if !cx.update(|cx| is_busy(&from, &projects_in(&from, cx), cx)) {
            break;
        }
        cx.background_executor().timer(POLL).await;
    }

    // In one step, so nothing can start in between.
    let (roots, unloaded) = cx.update(|cx| {
        let roots = projects_in(&from, cx);
        if is_busy(&from, &roots, cx)
            || !moving_folder::begin(from.clone(), from.with_file_name(&name), cx)
        {
            return Err(String::from(tr!("app.project_rename.project_is_busy")));
        }
        for window in windows(cx) {
            if window.shows(&from, cx) {
                window.update(cx, |ws, _, cx| folder_move::suspend_project(ws, cx));
            }
        }
        let unloaded = unload(&roots, cx);
        Ok((roots, unloaded))
    })?;

    match rename_folder(&from, name, unloaded.chats_saved, unloaded.histories, cx).await {
        Ok(to) => Ok(finish(&FolderMove::new(from, to), &roots, unloaded.projects, cx).await),
        Err(error) => {
            cx.update(|cx| resume(&from, unloaded.projects, cx));
            Err(error)
        }
    }
}

/// Renames the folder once its chats are saved and its history is written.
#[expect(
    clippy::future_not_send,
    reason = "awaited on the main thread by GPUI tasks that hold the non-Send AsyncApp"
)]
async fn rename_folder(
    folder: &Path,
    name: String,
    chats_saved: Vec<Task<Result<(), AgentError>>>,
    histories: Vec<Arc<HistoryStore>>,
    cx: &AsyncApp,
) -> Result<PathBuf, String> {
    for saved in chats_saved {
        if let Err(err) = saved.await {
            return Err(tr!("app.project_rename.could_not_save_the_chats", err));
        }
    }
    let executor = cx.background_executor().clone();
    for _ in 0..MAX_POLLS {
        if histories.iter().all(|store| Arc::strong_count(store) == 1) {
            break;
        }
        executor.timer(POLL).await;
    }
    drop(histories);

    let folder = folder.to_path_buf();
    let timer = executor.clone();
    executor
        .spawn(async move {
            let mut attempts = 0;
            loop {
                attempts += 1;
                match creso_projects::rename_entry(&folder, &name) {
                    // Windows refuses while a closed agent is still exiting.
                    Err(ProjectError::Io(err))
                        if cfg!(windows)
                            && err.kind() == ErrorKind::PermissionDenied
                            && attempts < MAX_POLLS =>
                    {
                        timer.timer(POLL).await;
                    }
                    result => return result,
                }
            }
        })
        .await
        .map_err(|err| error_text(&err))
}

/// The folder has its new name: moves everything that refers to it and opens it again.
#[expect(
    clippy::future_not_send,
    reason = "awaited on the main thread by GPUI tasks that hold the non-Send AsyncApp"
)]
async fn finish(
    moved: &FolderMove,
    roots: &[PathBuf],
    mut loaded: Vec<LoadedProject>,
    cx: &AsyncApp,
) -> Renamed {
    let projects: Vec<FolderMove> = roots
        .iter()
        .filter_map(|root| Some(FolderMove::new(root, moved.rebase(root)?)))
        .collect();
    let folder = moved.clone();
    // Before anything uses the new path: it would find no chats there and start new ones.
    let data_moved = cx
        .background_executor()
        .spawn(
            async move { data::move_project_data(&folder, &projects, &data::DataDirs::default()) },
        )
        .await;

    let (settings_moved, backups) = cx.update(|cx| {
        // A view that was drawn meanwhile may have loaded the old path again.
        for task in unload(roots, cx).chats_saved {
            task.detach();
        }
        for window in windows(cx) {
            window.update(cx, |ws, window, cx| {
                folder_move::follow_folder_move(ws, moved, window, cx);
            });
        }
        let backups = UnsavedBackups::follow_folder_move(moved.clone(), cx);
        app_state::follow_folder_move(moved, cx);
        let settings_moved = follow_in_settings(moved, cx);
        for project in &mut loaded {
            moved.apply(&mut project.root);
        }
        resume(moved.to(), loaded, cx);
        (settings_moved, backups)
    });
    // Closed without an answer when there are no backups.
    let backups_moved = backups.recv().await.unwrap_or(true);
    if data_moved && settings_moved && backups_moved {
        Renamed::Completely
    } else {
        Renamed::DataLeftBehind
    }
}

/// Returns whether every setting follows.
fn follow_in_settings(moved: &FolderMove, cx: &mut App) -> bool {
    let changed = crate::workspace_profiles::follow_folder_move(moved, cx);
    if let Err(err) = &changed {
        warn!(%err, "Workspace profiles do not follow a renamed project");
    }
    if let Some(profiles) = cx.try_global::<SharedAgentProfiles>() {
        let mut config = profiles.config.clone();
        if config.follow_folder_move(moved) {
            cx.update_global::<SharedAgentProfiles, _>(|profiles, _| profiles.persist(config));
        }
    }
    let mut saved = false;
    for window in windows(cx) {
        window.update(cx, |ws, _, cx| {
            // Every window at once: the ones that open the project again read their settings.
            if ws.config.follow_folder_move(moved) && !saved {
                ws.persist_config_async(cx);
                saved = true;
            }
        });
    }
    changed.is_ok()
}

/// Opens the projects at or inside `folder` again in the windows that show them.
fn resume_windows(folder: &Path, cx: &mut App) {
    for window in windows(cx) {
        if window.shows(folder, cx) {
            window.update(cx, |ws, window, cx| {
                if let Some(root) = ws.explorer.root_path().map(Path::to_path_buf) {
                    folder_move::resume_project(ws, &root, window, cx);
                }
            });
        }
    }
}

fn error_text(err: &ProjectError) -> String {
    match err {
        ProjectError::AlreadyExists(path) => tr!(
            "app.project_rename.folder_already_exists",
            path = crate::home_path::compact_home_path(path)
        ),
        ProjectError::InvalidEntryName(_) => {
            String::from(tr!("app.project_rename.name_cannot_be_used"))
        }
        _ => tr!("app.project_rename.could_not_rename_the_folder", err),
    }
}
