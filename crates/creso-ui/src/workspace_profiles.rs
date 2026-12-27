//! Workspace Profiles: named workspace setups (layout, panels, theme, font, shortcuts, terminal
//! panel, agent choices) that can be switched and assigned per project.
//!
//! The profiles file is read once, in the background, when a project opens or the profiles are
//! first shown, and a profile is applied only when it is chosen or its project opens. Nothing
//! polls, nothing runs per frame, and without profiles the session restores exactly as before.
//! See [`creso_core::workspace_profiles`] for what a profile holds.

mod bridge;
mod choices;
mod editor;
mod editor_view;
mod registry;

use gpui_kit::{App, Context, Window};

use crate::workspace::CresoWorkspace;

pub(crate) use bridge::{active_profile, apply_assigned, open_manage, switch};
#[cfg(test)]
pub(crate) use bridge::{create_from_current, remove};
pub(crate) use choices::{ProfileChoice, quick_open_entries};
pub(crate) use editor::ProfileEditor;
pub(crate) use registry::{ensure_loaded, follow_folder_move, forget_window};

/// The saved profiles (empty until they are read).
#[cfg(test)]
pub(crate) fn saved_profiles(cx: &App) -> &[creso_core::workspace_profiles::WorkspaceProfile] {
    registry::registry(cx).map_or(&[][..], |registry| registry.store.profiles())
}

/// Runs `choice` from Quick Open.
pub(crate) fn choose(
    ws: &mut CresoWorkspace,
    choice: ProfileChoice,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match choice {
        ProfileChoice::Switch(id) => switch(ws, id.as_deref(), window, cx),
        ProfileChoice::Manage => open_manage(ws, window, cx),
    }
}

/// `Workspace Profile: …` entries for Quick Open's `>` mode (only `Manage` until the profiles
/// are read).
pub(crate) fn quick_open_items(
    ws: &CresoWorkspace,
    query: &str,
    cx: &App,
) -> Vec<(String, ProfileChoice)> {
    let filter = query.trim_start().trim_start_matches('>');
    let profiles = registry::registry(cx).map_or(&[][..], |r| r.store.profiles());
    let active = active_profile(ws, cx).map(|profile| profile.id.as_str());
    quick_open_entries(profiles, active, filter)
}

/// Creates the Settings → Workspace Profiles editor when that page opens.
pub(crate) fn open_settings_page(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ensure_loaded(cx);
    let workspace = cx.weak_entity();
    let window_id = ws.window_id;
    let root = ws.explorer.root_path().map(std::path::Path::to_path_buf);
    if let Some(crate::modals::ActiveModal::Settings(settings)) = &mut ws.modal.active
        && settings.profiles.is_none()
    {
        settings.profiles = Some(gpui_kit::AppContext::new(cx, |cx| {
            ProfileEditor::new(workspace, window_id, root, window, cx)
        }));
    }
}
