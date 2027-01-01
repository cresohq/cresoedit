//! Shared `AppConfig`, keybindings, `ThemeCatalog`, and `ProjectStore` helpers: reading the
//! shared state, persisting it off the UI thread, and syncing changes into every open window.

use std::path::Path;

use creso_core::AppConfig;
use creso_kit::{App, BorrowAppContext, WindowId};
use creso_projects::{ProjectEntry, ProjectError, ProjectStore};
use tracing::warn;

use super::{AppState, open_windows, open_windows_where};
use crate::actions::rebind_keys;
use crate::theme::{CustomThemeSet, ThemeCatalog};
use crate::workspace::StartupNotice;

/// Returns a reference to the shared [`ThemeCatalog`].
pub(crate) fn themes(cx: &App) -> &ThemeCatalog {
    &cx.global::<AppState>().themes
}

/// Returns a reference to the shared [`ProjectStore`].
pub(crate) fn project_store(cx: &App) -> &ProjectStore {
    &cx.global::<AppState>().project_store
}

pub(crate) fn remember_git_commit_message(repo_root: &Path, message: &str, cx: &mut App) {
    cx.update_global::<AppState, _>(|state, _| {
        if state
            .project_store
            .remember_commit_message(repo_root, message)
            && let Err(err) = state.project_writer.send(state.project_store.clone())
        {
            warn!(?err, "Project writer stopped");
        }
    });
}

/// Updates the shared [`AppConfig`], persists `config.toml`, and synchronizes shared
/// preferences into all other open windows.
///
/// Sibling windows keep their own panel layout and UI zoom (sidebar / agent dock /
/// terminal sizes, visibility, and `ui_scale`) via [`AppConfig::preserve_window_layout`]
/// inside [`CresoWorkspace::sync_shared_config`](crate::workspace::CresoWorkspace::sync_shared_config).
pub(crate) fn update_and_persist_config(origin_window: WindowId, config: AppConfig, cx: &mut App) {
    persist_config_from(Some(origin_window), config, cx);
}

/// The settings all windows share.
pub(crate) fn config(cx: &App) -> &AppConfig {
    &cx.global::<AppState>().config
}

/// `origin_window` already shows `config`.
fn persist_config_from(origin_window: Option<WindowId>, config: AppConfig, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    cx.update_global::<AppState, _>(|state, _| {
        state.config = config.clone();
        if let Err(err) = state.config_writer.send(config.clone()) {
            warn!(?err, "Config writer stopped");
        }
    });
    let siblings = open_windows_where(cx, |tracked| Some(tracked.window_id) != origin_window);

    apply_app_services(&config, cx);

    if siblings.is_empty() {
        return;
    }

    cx.spawn(async move |cx| {
        for sibling in siblings {
            let config = config.clone();
            cx.update(|cx| {
                sibling.update(cx, |ws, window, cx| {
                    ws.sync_shared_config(config, window, cx);
                });
            });
        }
    })
    .detach();
}

/// Applies the app-wide services of `config` (Remote Companion, Creso Pilot, routines, the CPU
/// priority of agents, keeping the computer awake).
pub(super) fn apply_app_services(config: &AppConfig, cx: &mut App) {
    crate::interface_language::apply(&config.language, cx);
    crate::remote_bridge::RemoteService::apply_config(&config.remote, cx);
    creso_ui_chat::live_voice::apply(config, cx);
    crate::pilot::PilotHub::apply_setting(config.ai_workspace.pilot, cx);
    crate::routines::RoutinesHub::apply_setting(config.routines_enabled, cx);
    creso_ui_agents::chats::about_changed(cx);
    crate::keep_awake::KeepAwake::apply_setting(config.keep_awake, cx);
}

/// Reapplies the preset and customizable shortcuts of `config`, using the single
/// canonical tracked binding list.
pub(crate) fn reapply_keybindings(config: &AppConfig, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let previous = cx.global::<AppState>().bound_shortcuts.clone();
    let updated = rebind_keys(&config.keybindings, config.keymap_preset, &previous, cx);
    cx.update_global::<AppState, _>(|state, _| {
        state.bound_shortcuts = updated;
    });
}

/// Takes the pending launch notice (if any) so only the first workspace window shows it.
pub(crate) fn take_startup_notice(cx: &mut App) -> Option<StartupNotice> {
    if !cx.has_global::<AppState>() {
        return None;
    }
    cx.update_global::<AppState, _>(|state, _| state.pending_notice.take())
}

/// Replaces user-loaded custom themes in the shared [`ThemeCatalog`] and refreshes all windows.
pub(crate) fn replace_custom_themes(sets: Vec<(String, CustomThemeSet)>, cx: &mut App) {
    update_theme_catalog(cx, |themes| themes.replace_custom(sets));
}

/// Replaces the themes of installed theme packages and refreshes all windows.
pub(crate) fn replace_package_themes(
    key: crate::theme::PackageKey,
    sets: Vec<(String, CustomThemeSet)>,
    cx: &mut App,
) {
    update_theme_catalog(cx, |themes| themes.replace_packaged(key, sets));
}

fn update_theme_catalog(cx: &mut App, change: impl FnOnce(&mut crate::theme::ThemeCatalog)) {
    if !cx.has_global::<AppState>() {
        return;
    }
    cx.update_global::<AppState, _>(|state, _| change(&mut state.themes));
    for target in open_windows(cx) {
        target.update(cx, |ws, window, cx| ws.refresh_appearance(window, cx));
    }
    crate::remote_bridge::RemoteService::sync_themes(cx);
}

/// Adds or opens `dir` in the shared [`ProjectStore`], persists `projects.toml`, notifies all
/// windows, and returns `(entry, is_new)` where `is_new` is `true` only when the project was not
/// known yet.
pub(crate) fn add_or_open_project_with_status(
    dir: &Path,
    cx: &mut App,
) -> Result<(ProjectEntry, bool), ProjectError> {
    let result = cx.update_global::<AppState, _>(|state, _| {
        let added = state.project_store.add_or_open_with_status(dir)?;
        if let Err(err) = state.project_writer.send(state.project_store.clone()) {
            warn!(?err, "Project writer stopped");
        }
        Ok(added)
    });
    if result.is_ok() {
        notify_all_windows_async(cx);
    }
    result
}

/// Registers `dir` in the shared [`ProjectStore`] without opening it, persists `projects.toml`,
/// and notifies all windows.
pub(crate) fn add_saved_project(dir: &Path, cx: &mut App) -> Result<ProjectEntry, ProjectError> {
    let result = cx.update_global::<AppState, _>(|state, _| {
        let entry = state.project_store.add(dir)?;
        if let Err(err) = state.project_writer.send(state.project_store.clone()) {
            warn!(?err, "Project writer stopped");
        }
        Ok(entry)
    });
    if result.is_ok() {
        notify_all_windows_async(cx);
    }
    result
}

fn persist_project_store(state: &AppState) {
    if let Err(err) = state.project_writer.send(state.project_store.clone()) {
        warn!(?err, "Project writer stopped");
    }
}

/// Updates saved tabs, split layout, expanded directories, and Project Search state for
/// `root_path`.
pub(crate) fn update_project_session(
    root_path: &Path,
    session: creso_projects::ProjectSession,
    cx: &mut App,
) {
    if !cx.has_global::<AppState>() {
        return;
    }
    cx.update_global::<AppState, _>(|state, _| {
        if state.project_store.update_session(root_path, session) {
            persist_project_store(state);
        }
    });
}

/// Toggles favorite/pinned state of a saved project and refreshes all open windows.
pub(crate) fn toggle_project_pin(root_path: &Path, cx: &mut App) -> bool {
    change_projects(cx, |store| store.toggle_pin(root_path))
}

/// Sets a saved project aside, or brings it back, and refreshes all open windows.
pub(crate) fn toggle_project_aside(root_path: &Path, cx: &mut App) -> bool {
    change_projects(cx, |store| store.toggle_set_aside(root_path))
}

/// Saves the projects and refreshes all open windows if `change` says that it changed something.
fn change_projects(
    cx: &mut App,
    change: impl FnOnce(&mut creso_projects::ProjectStore) -> bool,
) -> bool {
    let changed = cx.update_global::<AppState, _>(|state, _| {
        let changed = change(&mut state.project_store);
        if changed {
            persist_project_store(state);
        }
        changed
    });
    if changed {
        notify_all_windows_async(cx);
    }
    changed
}

/// Removes a project from the shared [`ProjectStore`] and refreshes all open windows.
pub(crate) fn remove_saved_project(root_path: &Path, cx: &mut App) -> bool {
    change_projects(cx, |store| store.remove(root_path))
}

/// Points the saved projects to their new paths after a project folder was renamed.
pub(crate) fn follow_folder_move(moved: &creso_core::FolderMove, cx: &mut App) {
    cx.update_global::<AppState, _>(|state, _| {
        state.project_store.follow_folder_move(moved);
        persist_project_store(state);
    });
    notify_all_windows_async(cx);
}

/// Redraws every open window, after the update that is running now.
fn notify_all_windows_async(cx: &App) {
    let windows = open_windows(cx);
    if windows.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        for window in windows {
            let _ = window.workspace.update(cx, |_, cx| cx.notify());
        }
    })
    .detach();
}
