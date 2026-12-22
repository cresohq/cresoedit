//! Workspace wiring for Pilot views.

pub(crate) mod automation;

use creso_ui_pilot::{WindowAction, WindowActions};
use gpui_kit::{AppContext as _, Context, WeakEntity, Window};

use crate::modals::ActiveModal;
use crate::settings_modal::SettingsCategory;
use crate::workspace::{CresoWorkspace, pull_requests};

pub(crate) use creso_ui_pilot::pilot::{
    Follow, ModelCatalog, ModelChoice, PilotHub, PilotIndicator, PilotProject, PilotSettingsEditor,
    PilotSettingsPage, PilotView, live_catalog_menu, remote,
};

pub(crate) fn window_actions(workspace: WeakEntity<CresoWorkspace>) -> WindowActions {
    WindowActions::new(move |action, window, cx| {
        let _ = workspace.update(cx, |ws, cx| match action {
            WindowAction::OpenPilot => {
                close_settings(ws, window, cx);
                pull_requests::open_pilot_view(ws, window, cx);
            }
            WindowAction::OpenPilotSettings => open_settings(ws, None, window, cx),
            WindowAction::OpenFile(path) => {
                close_settings(ws, window, cx);
                ws.open_paths_async(vec![path], window, cx);
                ws.agent_fullscreen_open = false;
                cx.notify();
            }
            WindowAction::ShowChat(local_id) => {
                pull_requests::show_agent_chat(ws, local_id, window, cx);
            }
            WindowAction::InstallGitHubCli => pull_requests::install_gh_cli(window, cx),
            WindowAction::SignInToGitHub => pull_requests::run_gh_auth_login(ws, window, cx),
        });
    })
}

/// Closes the Settings window, so what opens next is visible.
fn close_settings(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if matches!(ws.modal.active, Some(ActiveModal::Settings(_))) {
        ws.dismiss_modal(window, cx);
    }
}

/// Creates the Settings → Creso Pilot editor of this window's project when that page opens.
pub(crate) fn open_settings_page(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if crate::environments::active_root(ws).is_none() {
        return;
    }
    // The Pilot view uses the same path, so both edit the same runner's settings.
    let project = ws.bound_agent_cwd(cx);
    let pilot = PilotHub::project(&project, cx);
    let workspace = cx.weak_entity();
    if let Some(ActiveModal::Settings(settings)) = &mut ws.modal.active
        && settings
            .pilot
            .as_ref()
            .is_none_or(|editor| editor.read(cx).pilot() != &pilot)
    {
        let host = window_actions(workspace);
        settings.pilot = Some(cx.new(|cx| PilotSettingsEditor::new(pilot, host, window, cx)));
    }
}

/// Opens Settings → Creso Pilot, on `page` if given.
pub(crate) fn open_settings(
    ws: &mut CresoWorkspace,
    page: Option<PilotSettingsPage>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if !matches!(ws.modal.active, Some(ActiveModal::Settings(_))) {
        ws.open_settings_modal(window, cx);
    }
    ws.set_settings_category(SettingsCategory::Pilot, window, cx);
    if let Some(page) = page
        && let Some(ActiveModal::Settings(settings)) = &ws.modal.active
        && let Some(editor) = settings.pilot.clone()
    {
        editor.update(cx, |editor, cx| editor.show_page(page, cx));
    }
}
