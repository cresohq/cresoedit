//! Workspace wiring for profiles: switching, saving the current setup, renaming, removing, and
//! restoring a project's profile when it opens.
//!
//! Free functions over [`CresoWorkspace`] so the coordinator does not grow another `impl` file.
//! A switch only changes layout and settings: open tabs (with unsaved edits), terminals and
//! agent chats stay as they are. Hiding the terminal panel keeps its shells running, and hiding
//! the agent dock keeps running agents working.

use std::path::{Path, PathBuf};

use creso_core::workspace_profiles::{ApplyReport, ProfileSettings, WorkspaceProfile};
use gpui_kit::{App, Context, Window, WindowId};

use super::registry::{self, ProfilesLoad};
use crate::app_state::{self, AppState};
use crate::settings_modal::SettingsCategory;
use crate::workspace::CresoWorkspace;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// Root of the window's project, if one is open.
fn project_root(ws: &CresoWorkspace) -> Option<PathBuf> {
    ws.explorer.root_path().map(Path::to_path_buf)
}

/// The profile this window uses: its project's assignment, or the window's own choice when it
/// has no project.
pub(crate) fn active_profile<'a>(ws: &CresoWorkspace, cx: &'a App) -> Option<&'a WorkspaceProfile> {
    let registry = registry::registry(cx)?;
    ws.explorer.root_path().map_or_else(
        || registry.window_choice(ws.window_id),
        |root| registry.store.assigned(root),
    )
}

/// The current setup of this window, as a profile would save it.
pub(crate) fn capture(ws: &CresoWorkspace) -> ProfileSettings {
    ProfileSettings::capture(&ws.config, ws.terminal_open)
}

/// Restores the profile assigned to the project that just opened. Nothing happens without an
/// assignment: the window keeps the setup its session restored.
pub(crate) fn apply_assigned(
    ws: &mut CresoWorkspace,
    root: &Path,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    registry::ensure_loaded(cx);
    let Some((load, assigned)) = registry::registry(cx).map(|registry| {
        (
            registry.load.clone(),
            registry.store.assigned(root).cloned(),
        )
    }) else {
        return;
    };
    match load {
        ProfilesLoad::Loading => registry::defer_apply(ws.window_id, root.to_path_buf(), cx),
        ProfilesLoad::Failed(_) => {}
        ProfilesLoad::Loaded => {
            if let Some(profile) = assigned {
                let report = apply_settings(ws, &profile.settings, window, cx);
                report_missing(ws, &report);
            }
        }
    }
}

/// Restores the profiles of projects that opened while the profiles were still being read.
pub(super) fn apply_after_load(pending: Vec<(WindowId, PathBuf)>, cx: &mut App) {
    for (window_id, root) in pending {
        let Some((handle, weak)) = cx.try_global::<AppState>().and_then(|state| {
            state
                .windows
                .iter()
                .find(|tracked| tracked.window_id == window_id)
                .map(|tracked| (tracked.handle, tracked.workspace.clone()))
        }) else {
            continue;
        };
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(entity) = weak.upgrade() {
                entity.update(cx, |ws, cx| {
                    if ws.explorer.root_path() == Some(root.as_path()) {
                        apply_assigned(ws, &root, window, cx);
                    }
                });
            }
        });
    }
}

/// Switches this window to profile `id`, or to no profile with `None`. In a project window the
/// choice is saved as the project's profile.
pub(crate) fn switch(
    ws: &mut CresoWorkspace,
    id: Option<&str>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let profile = match id {
        Some(id) => {
            let found = registry::registry(cx)
                .and_then(|r| r.store.get(id))
                .cloned();
            let Some(profile) = found else {
                ws.set_error(tr!("app.workspace_profiles.this_profile_no_longer_exists"));
                cx.notify();
                return;
            };
            Some(profile)
        }
        None => None,
    };
    if let Err(err) = remember_choice(ws, id, cx) {
        ws.set_error(err);
        cx.notify();
        return;
    }
    match profile {
        Some(profile) => {
            let report = apply_settings(ws, &profile.settings, window, cx);
            ws.set_info(tr!(
                "app.workspace_profiles.switched_to_profile_open_tabs",
                profile = profile.name
            ));
            report_missing(ws, &report);
        }
        None => ws.set_info(tr!(
            "app.workspace_profiles.no_workspace_profile_this_window_keeps"
        )),
    }
    cx.notify();
}

/// Saves this window's setup as a new profile named `name` and makes it the window's profile.
///
/// # Errors
///
/// The message to show when the name is not usable or the profiles are not loaded.
pub(crate) fn create_from_current(
    ws: &mut CresoWorkspace,
    name: &str,
    cx: &mut WorkspaceCx<'_>,
) -> Result<(), String> {
    let settings = capture(ws);
    let id = registry::modify(cx, |store| store.create(name, settings))?;
    remember_choice(ws, Some(&id), cx)?;
    ws.set_info(tr!(
        "app.workspace_profiles.saved_the_current_setup_as_profile",
        name = name.trim()
    ));
    cx.notify();
    Ok(())
}

/// Replaces what profile `id` restores with this window's current setup.
pub(crate) fn update_from_current(ws: &mut CresoWorkspace, id: &str, cx: &mut WorkspaceCx<'_>) {
    let settings = capture(ws);
    let result = registry::modify(cx, |store| {
        store.update(id, settings)?;
        Ok(store.get(id).map(|profile| profile.name.clone()))
    });
    match result {
        Ok(name) => ws.set_info(tr!(
            "app.workspace_profiles.updated_profile_from_the_current_setup",
            name = name.unwrap_or_default()
        )),
        Err(err) => ws.set_error(err),
    }
    cx.notify();
}

/// Renames profile `id`.
///
/// # Errors
///
/// The message to show when the name is not usable or the profile is gone.
pub(crate) fn rename(id: &str, name: &str, cx: &mut App) -> Result<(), String> {
    registry::modify(cx, |store| store.rename(id, name))
}

/// Removes profile `id`. Windows and projects that used it keep their current setup.
pub(crate) fn remove(ws: &mut CresoWorkspace, id: &str, cx: &mut WorkspaceCx<'_>) {
    match registry::modify(cx, |store| store.remove(id)) {
        Ok(profile) => ws.set_info(tr!(
            "app.workspace_profiles.removed_profile_windows_that_used_it",
            profile = profile.name
        )),
        Err(err) => ws.set_error(err),
    }
    cx.notify();
}

/// Opens Settings → Workspace Profiles.
pub(crate) fn open_manage(ws: &mut CresoWorkspace, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
    if !matches!(
        &ws.modal.active,
        Some(crate::modals::ActiveModal::Settings(_))
    ) {
        ws.open_settings_modal(window, cx);
    }
    ws.set_settings_category(SettingsCategory::Profiles, window, cx);
}

/// Saves `id` as this project's profile, or as the window's own choice without a project.
fn remember_choice(
    ws: &CresoWorkspace,
    id: Option<&str>,
    cx: &mut WorkspaceCx<'_>,
) -> Result<(), String> {
    if let Some(root) = project_root(ws) {
        return registry::modify(cx, |store| store.assign(&root, id)).map(|_| ());
    }
    registry::set_window_choice(ws.window_id, id, cx);
    Ok(())
}

/// Applies `settings` to this window. Changes nothing (and writes nothing) when the window
/// already matches.
fn apply_settings(
    ws: &mut CresoWorkspace,
    settings: &ProfileSettings,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) -> ApplyReport {
    let mut next = ws.config.clone();
    let report = settings.apply_to(&mut next, |id| {
        app_state::themes(cx)
            .get(id)
            .map(|entry| entry.config.mode.is_dark())
    });
    if next != ws.config {
        let hides_sidebar = ws.config.sidebar_visible && !next.sidebar_visible;
        let shows_dock = !ws.config.agent_dock_visible && next.agent_dock_visible;
        if hides_sidebar && CresoWorkspace::sidebar_has_focus(window) {
            // A hidden field cannot receive keys (#94).
            ws.focus_active_editor(window, cx);
        }
        ws.apply_config_live(next, window, cx);
        if shows_dock {
            ws.sync_workspace_chat_store(window, cx);
        }
    }
    if let Some(open) = settings.terminal_open
        && open != ws.terminal_open
    {
        ws.toggle_terminal(window, cx);
    }
    report
}

fn report_missing(ws: &mut CresoWorkspace, report: &ApplyReport) {
    if let Some(theme) = &report.missing_theme {
        ws.set_error(tr!(
            "app.workspace_profiles.the_profiles_theme_is_not_installed",
            theme
        ));
    }
}
