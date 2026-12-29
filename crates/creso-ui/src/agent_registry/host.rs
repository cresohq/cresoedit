//! Connects the session registry to the window and app services that own its UI.

use creso_kit::App;
use creso_ui_agents::editor::AgentHost;

use super::desktop;
use crate::app_state::AppState;

pub(crate) fn install(cx: &mut App) {
    cx.set_global(AgentHost {
        config: |cx| cx.try_global::<AppState>().map(|app| &app.config),
        launch_environment: crate::environments::agent_launch_env,
        attach_mcp: crate::extension_mcp::attach,
        revoke_chat: crate::creso_mcp::revoke_chat,
        restore_cwd: |project, cwd, title, cx| {
            creso_ui_pilot::pilot::chat_cwd_restore(
                project,
                cwd,
                title,
                creso_ui_git::pull_requests::prepare_fix_worktree,
                cx,
            )
        },
        pilot_control: crate::pilot::remote::handle_control,
        routine_action: creso_ui_pilot::routines::remote_edit::handle,
        sync_remote_workspaces: crate::remote_bridge::sync_all_workspaces_if_needed,
        record_turn_activity: crate::local_history::record_turn_activity,
        chat_file_changes: crate::local_history::chat_file_changes,
        refresh_git: desktop::refresh_git,
        chats_applied: desktop::chats_applied,
        refused: desktop::show_refusal,
    });
}
