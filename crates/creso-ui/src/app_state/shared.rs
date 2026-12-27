//! Shared `AppConfig`, keybindings, `ThemeCatalog`, and `ProjectStore` helpers: reading the
//! shared state, persisting it off the UI thread, and syncing changes into every open window.

use std::path::Path;

use creso_core::AppConfig;
use creso_projects::{ProjectEntry, ProjectError, ProjectStore};
use gpui_kit::{AnyWindowHandle, App, BorrowAppContext, WeakEntity, WindowId};
use tracing::warn;

use super::AppState;
use crate::actions::rebind_keys;
use crate::theme::{CustomThemeSet, ThemeCatalog};
use crate::workspace::{CresoWorkspace, StartupNotice};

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
/// inside [`CresoWorkspace::sync_shared_config`].
pub(crate) fn update_and_persist_config(origin_window: WindowId, config: AppConfig, cx: &mut App) {
    persist_config_from(Some(origin_window), config, cx);
}

/// Saves the project at `path` and makes it available to paired devices, for a change that no
/// window made.
pub(crate) fn add_remote_project(path: &Path, cx: &mut App) {
    let config = cx.update_global::<AppState, _>(|state, _| {
        match state.project_store.add(path) {
            Ok(_) => persist_project_store(state),
            Err(err) => warn!(?err, "Could not save a project added in a Live call"),
        }
        let mut config = state.config.clone();
        config.remote.add_pinned_project(path).then_some(config)
    });
    if let Some(config) = config {
        persist_config_from(None, config, cx);
    }
    notify_all_windows_async(cx);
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
    let siblings: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
        .update_global::<AppState, _>(|state, _| {
            state.config = config.clone();
            if let Err(err) = state.config_writer.send(config.clone()) {
                warn!(?err, "Config writer stopped");
            }
            state
                .windows
                .iter()
                .filter(|tracked| Some(tracked.window_id) != origin_window)
                .map(|tracked| (tracked.handle, tracked.workspace.clone()))
                .collect()
        });

    apply_app_services(&config, cx);

    if siblings.is_empty() {
        return;
    }

    cx.spawn(async move |cx| {
        for (handle, weak_ws) in siblings {
            let cfg = config.clone();
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(entity) = weak_ws.upgrade() {
                    entity.update(cx, |ws, cx| {
                        ws.sync_shared_config(cfg, window, cx);
                    });
                }
            });
        }
    })
    .detach();
}

/// Applies the app-wide services of `config` (Remote Companion, Creso Pilot, routines, keeping the
/// computer awake, the MCP server).
pub(super) fn apply_app_services(config: &AppConfig, cx: &mut App) {
    crate::interface_language::apply(&config.language, cx);
    crate::remote_bridge::RemoteService::apply_config(&config.remote, cx);
    crate::remote_bridge::RemoteService::set_planned_messages_enabled(
        config.planned_messages_enabled,
        cx,
    );
    crate::remote_bridge::RemoteService::set_read_aloud_enabled(config.read_aloud, cx);
    crate::live_call::set_voice_speed(config.voice_speed, cx);
    crate::pilot::PilotHub::apply_setting(config.ai_workspace.pilot, cx);
    crate::routines::RoutinesHub::apply_setting(config.routines_enabled, cx);
    crate::keep_awake::KeepAwake::apply_setting(config.keep_awake, cx);
    crate::creso_mcp::apply_setting(crate::creso_mcp::groups_from_config(config), cx);
}

/// Reapplies the shortcut style and the customizable shortcuts of `config`, using the single
/// canonical tracked binding list.
pub(crate) fn reapply_keybindings(config: &AppConfig, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let previous = cx.global::<AppState>().bound_shortcuts.clone();
    let updated = rebind_keys(
        &config.keybindings,
        config.shortcut_style,
        config.keymap_preset,
        &previous,
        cx,
    );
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
    let targets: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
        .update_global::<AppState, _>(|state, _| {
            change(&mut state.themes);
            state
                .windows
                .iter()
                .map(|tracked| (tracked.handle, tracked.workspace.clone()))
                .collect()
        });

    for (handle, weak_ws) in targets {
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(entity) = weak_ws.upgrade() {
                entity.update(cx, |ws, cx| {
                    ws.refresh_appearance(window, cx);
                });
            }
        });
    }
    crate::remote_bridge::RemoteService::sync_themes(cx);
}

/// Adds or opens `dir` in the shared [`ProjectStore`], persists `projects.toml`, and notifies all windows.
pub(crate) fn add_or_open_project(dir: &Path, cx: &mut App) -> Result<ProjectEntry, ProjectError> {
    let result = cx.update_global::<AppState, _>(|state, _| {
        let entry = state.project_store.add_or_open(dir)?;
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
    let changed = cx.update_global::<AppState, _>(|state, _| {
        let changed = state.project_store.toggle_pin(root_path);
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
    let changed = cx.update_global::<AppState, _>(|state, _| {
        let changed = state.project_store.remove(root_path);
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

/// Points the saved projects to their new paths after a project folder was renamed.
pub(crate) fn follow_folder_move(moved: &creso_core::FolderMove, cx: &mut App) {
    cx.update_global::<AppState, _>(|state, _| {
        state.project_store.follow_folder_move(moved);
        persist_project_store(state);
    });
    notify_all_windows_async(cx);
}

fn notify_all_windows_async(cx: &App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let targets: Vec<WeakEntity<CresoWorkspace>> = cx
        .global::<AppState>()
        .windows
        .iter()
        .map(|tracked| tracked.workspace.clone())
        .collect();
    if targets.is_empty() {
        return;
    }

    cx.spawn(async move |cx| {
        for weak_ws in targets {
            cx.update(|cx| {
                if let Some(entity) = weak_ws.upgrade() {
                    entity.update(cx, |_, cx| cx.notify());
                }
            });
        }
    })
    .detach();
}
