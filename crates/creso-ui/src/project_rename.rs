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
use std::time::{Duration, SystemTime};

use async_channel::Receiver;
use creso_chats_client::copy::ChatsCopy;
use creso_chats_client::protocol::{Answer, Command};
use creso_chats_client::store::StoreError;
use creso_chats_client::words::ChatError;
use creso_core::FolderMove;
use creso_history::HistoryStore;
use creso_kit::{App, AsyncApp, BorrowAppContext as _};
use creso_projects::ProjectError;
use creso_ui_agents::chats::{self, Answered, ManagerState};
use creso_ui_agents::wording::store_error;
use creso_ui_shared::moving_folder;
use tracing::warn;

pub(crate) use dialog::{RenameProjectModal, open_rename_project, render_rename_project_card};

use crate::app_state::{self, AppState, OpenWindow, SharedAgentProfiles, open_windows};
use crate::environments;
use crate::local_history::LocalHistory;
use crate::unsaved_backups::UnsavedBackups;
use crate::workspace::folder_move;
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

/// Whether `window` shows the project at `folder` or one inside it.
fn shows(window: &OpenWindow, folder: &Path, cx: &App) -> bool {
    window.workspace.upgrade().is_some_and(|ws| {
        ws.read(cx)
            .explorer
            .root_path()
            .is_some_and(|root| root.starts_with(folder))
    })
}

/// Every project at or inside `folder` that is saved, open, or loaded. A project taken off the
/// list may still be open or have agents running.
fn projects_in(folder: &Path, cx: &App) -> Vec<PathBuf> {
    let mut roots = BTreeSet::from([folder.to_path_buf()]);
    roots.extend(app_state::project_store(cx).projects_within(folder));
    roots.extend(open_windows(cx).iter().filter_map(|window| {
        let workspace = window.workspace.upgrade()?;
        workspace
            .read(cx)
            .explorer
            .root_path()
            .map(Path::to_path_buf)
    }));
    let loaded = chats::copy(cx).into_iter().flat_map(ChatsCopy::projects);
    roots.extend(loaded.map(|(project, _)| project.to_path_buf()));
    roots.extend(activity::loaded_projects(cx));
    roots.extend(environments::loaded_projects(cx).cloned());
    roots.retain(|root| root.starts_with(folder));
    roots.into_iter().collect()
}

/// Whether anything would be interrupted by moving `folder` with the projects `roots`.
fn is_busy(folder: &Path, roots: &[PathBuf], cx: &App) -> bool {
    let project_busy = roots.iter().any(|root| {
        // The chat logic decides when it is asked to let go; this saves suspending the windows.
        chats::project(root, cx).is_some_and(|project| project.is_busy(SystemTime::now()))
            || !activity::can_unload(root, cx)
            || !environments::can_unload(root, cx)
    });
    project_busy
        || cx
            .global::<AppState>()
            .git_worktree_root
            .as_deref()
            .is_some_and(|root| root.starts_with(folder))
        || open_windows(cx).iter().any(|window| {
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
    routines: bool,
}

/// What was let go of before the folder is renamed.
struct Unloaded {
    projects: Vec<LoadedProject>,
    /// Answered with [`Answer::Unloaded`] once the chats are saved.
    chats: Receiver<Answered>,
    histories: Vec<Arc<HistoryStore>>,
}

/// Forgets everything loaded for the projects `roots`.
fn unload(roots: &[PathBuf], cx: &mut App) -> Unloaded {
    let projects = roots.to_vec();
    let mut unloaded = Unloaded {
        projects: Vec::new(),
        chats: chats::answer(Command::Unload { projects }, cx),
        histories: Vec::new(),
    };
    for root in roots {
        unloaded.projects.push(LoadedProject {
            root: root.clone(),
            routines: activity::has_routines(root, cx),
        });
        activity::unload(root, cx);
        environments::forget(root, cx);
        unloaded.histories.extend(LocalHistory::forget(root, cx));
    }
    unloaded
}

/// Ends the rename: the folder is at `folder` for good, so everything may use it again. `chats` are
/// the projects whose chats were loaded, and whether they are pinned for the Remote Companion.
fn resume(folder: &Path, projects: Vec<LoadedProject>, chats: Vec<(PathBuf, bool)>, cx: &mut App) {
    moving_folder::end(cx);
    resume_windows(folder, cx);
    for (project, pinned) in chats {
        chats::tell(Command::Load { project, pinned }, cx);
    }
    for project in projects {
        if project.routines {
            activity::reload_routines(&project.root, cx);
        }
    }
    for window in open_windows(cx) {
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

    // The logic lets go of the chats before the folder may move, so somebody has to answer.
    let is_ready = |cx: &mut App| {
        let state = chats::manager_state(cx);
        state.is_none_or(|state| *state == ManagerState::Running)
    };
    for _ in 0..MAX_POLLS {
        if cx.update(is_ready) {
            break;
        }
        cx.background_executor().timer(POLL).await;
    }
    if !cx.update(is_ready) {
        return Err(String::from(tr!("app.project_rename.chats_not_ready")));
    }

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
        for window in open_windows(cx) {
            if shows(&window, &from, cx) {
                window.update(cx, |ws, _, cx| folder_move::suspend_project(ws, cx));
            }
        }
        let unloaded = unload(&roots, cx);
        Ok((roots, unloaded))
    })?;

    let Unloaded {
        projects: loaded,
        chats,
        histories,
    } = unloaded;
    let (chats, not_saved) = match chats.recv().await {
        Ok(Ok(Answer::Unloaded { projects, error })) => (projects, error),
        // The logic let go of nothing.
        answer => {
            cx.update(|cx| resume(&from, loaded, Vec::new(), cx));
            let refused = answer.ok().and_then(Result::err);
            return Err(refused.unwrap_or(ChatError::RegistryUnavailable).text());
        }
    };
    let projects = moved_projects(&FolderMove::new(&from, from.with_file_name(&name)), &roots);
    let renamed = match not_saved {
        Some(error) => Err(could_not_save(&error)),
        None => rename_folder(&from, name, histories, projects, cx).await,
    };
    match renamed {
        Ok(to) => Ok(finish(&FolderMove::new(from, to), &roots, loaded, chats, cx).await),
        Err(error) => {
            // Forgets the move, as the folder kept its name.
            finish_chats(cx).await;
            cx.update(|cx| resume(&from, loaded, chats, cx));
            Err(error)
        }
    }
}

fn could_not_save(error: &StoreError) -> String {
    let err = store_error(error);
    tr!("app.project_rename.could_not_save_the_chats", err)
}

/// Takes the chats along if their folder was renamed. Returns whether that worked.
#[expect(
    clippy::future_not_send,
    reason = "awaited on the main thread by GPUI tasks that hold the non-Send AsyncApp"
)]
async fn finish_chats(cx: &AsyncApp) -> bool {
    let finished = cx.update(|cx| chats::answer(Command::FinishMove, cx));
    match finished.recv().await {
        Ok(Ok(_)) => true,
        Ok(Err(error)) => {
            warn!(%error, "The chats of a renamed project stayed behind");
            false
        }
        Err(_) => false,
    }
}

/// Renames the folder once its history is written. Its chats are saved.
#[expect(
    clippy::future_not_send,
    reason = "awaited on the main thread by GPUI tasks that hold the non-Send AsyncApp"
)]
async fn rename_folder(
    folder: &Path,
    name: String,
    histories: Vec<Arc<HistoryStore>>,
    projects: Vec<FolderMove>,
    cx: &AsyncApp,
) -> Result<PathBuf, String> {
    let folders = data::pilot_folders(&projects, &data::DataDirs::default());
    let begun = cx.update(|cx| chats::answer(Command::BeginMove { projects, folders }, cx));
    match begun.recv().await {
        Ok(Ok(_)) => {}
        Ok(Err(ChatError::NotSaved(error))) => return Err(could_not_save(&error)),
        answer => {
            let refused = answer.ok().and_then(Result::err);
            return Err(refused.unwrap_or(ChatError::RegistryUnavailable).text());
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

/// Where the projects `roots` are after `moved`.
fn moved_projects(moved: &FolderMove, roots: &[PathBuf]) -> Vec<FolderMove> {
    let projects = roots.iter();
    projects
        .filter_map(|root| Some(FolderMove::new(root, moved.rebase(root)?)))
        .collect()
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
    mut chats: Vec<(PathBuf, bool)>,
    cx: &AsyncApp,
) -> Renamed {
    let projects = moved_projects(moved, roots);
    let folder = moved.clone();
    // Before anything uses the new path: it would find no chats there and start new ones.
    let data_moved = cx
        .background_executor()
        .spawn(
            async move { data::move_project_data(&folder, &projects, &data::DataDirs::default()) },
        )
        .await;
    let chats_moved = finish_chats(cx).await;

    let (settings_moved, backups) = cx.update(|cx| {
        // A view that was drawn meanwhile may have loaded the old path again.
        drop(unload(roots, cx));
        for window in open_windows(cx) {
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
        for (project, _) in &mut chats {
            moved.apply(project);
        }
        resume(moved.to(), loaded, chats, cx);
        (settings_moved, backups)
    });
    // Closed without an answer when there are no backups.
    let backups_moved = backups.recv().await.unwrap_or(true);
    if data_moved && chats_moved && settings_moved && backups_moved {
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
    for window in open_windows(cx) {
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
    for window in open_windows(cx) {
        if shows(&window, folder, cx) {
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
