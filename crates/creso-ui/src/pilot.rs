//! Workspace wiring for Pilot views.

pub(crate) mod automation;

use creso_ui_pilot::{WindowAction, WindowActions};
use gpui_kit::WeakEntity;

use crate::workspace::{CresoWorkspace, pull_requests};

pub(crate) use creso_ui_pilot::pilot::{
    Follow, ModelCatalog, ModelChoice, PilotHub, PilotIndicator, PilotProject, PilotView,
    live_catalog_menu, remote,
};

pub(crate) fn window_actions(workspace: WeakEntity<CresoWorkspace>) -> WindowActions {
    WindowActions::new(move |action, window, cx| {
        let _ = workspace.update(cx, |ws, cx| match action {
            WindowAction::OpenPilot => pull_requests::open_pilot_view(ws, window, cx),
            WindowAction::OpenFile(path) => {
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
