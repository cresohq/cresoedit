//! Connects the session registry to the window and app services that own its UI.

use std::collections::HashSet;
use std::path::Path;

use creso_agents::LocalSessionId;
use creso_kit::{App, Context};
use creso_ui_agents::host::{AgentHost, QueueEdit};

use super::{
    AgentRegistry, EphemeralFailure, EphemeralResult, desktop, sanitize_ai_commit_message,
};
use crate::agent_panel::SessionViewUi;
use crate::app_state::{
    AppState, OpenWindow, notify_open_windows, open_windows, open_windows_with_ids,
};
use crate::git_panel::AiCommitGenState;
use crate::workspace::CresoWorkspace;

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
        notify_desktop_agents_batch: desktop::notify_desktop_agents_batch,
        tick_desktop_clocks: desktop::tick_desktop_clocks,
        reconcile_window_selections: desktop::reconcile_window_selections,
        cli_notice: broadcast_status_notice,
        notify_all_windows: notify_open_windows,
        ephemeral_result: notify_window_commit_result,
        update_queue_edit,
        refresh_git: refresh_git_in_open_window,
        select_chat: select_chat_in_attached_windows,
        pin_timeline: pin_windows_timeline_to_bottom,
    });
}

fn update_queue_edit(
    cwd: &Path,
    chat_id: &str,
    prompt_id: u64,
    action: QueueEdit,
    cx: &mut App,
) -> bool {
    update_chat_ui_in_windows(cwd, chat_id, cx, |ui| match action {
        QueueEdit::Check { resume_queue } => {
            if let Some(edit) = ui.queue_edit.as_mut().filter(|edit| edit.id == prompt_id) {
                edit.resume_queue |= resume_queue;
                return true;
            }
            false
        }
        QueueEdit::Discard => ui.discard_queue_edit(prompt_id),
    })
}

fn notify_window_commit_result(
    owner_window_id: u64,
    local_id: LocalSessionId,
    result: EphemeralResult,
    cx: &mut App,
) {
    if let Some(window) = open_windows_with_ids(cx, &HashSet::from([owner_window_id])).first() {
        window.update(cx, |ws, _, cx| {
            handle_ephemeral_result(ws, local_id, result, cx);
        });
    }
}

/// Receives the completed or failed result of a window-owned ephemeral turn: an inline edit,
/// a proposal for a merge conflict, or an AI commit message.
fn handle_ephemeral_result(
    ws: &mut CresoWorkspace,
    local_id: LocalSessionId,
    result: EphemeralResult,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(result) = crate::inline_edit::handle_result(ws, local_id, result, cx) else {
        return;
    };
    let Some(result) = crate::workspace::merge_conflicts::handle_result(ws, local_id, result, cx)
    else {
        return;
    };
    if ws.git.ai_commit_gen.session_id() != Some(local_id) {
        return;
    }
    ws.git.ai_commit_gen = AiCommitGenState::Idle;
    let target_repo = ws.git.ai_commit_gen_repo.take();
    match result.map(|text| text.map(|text| sanitize_ai_commit_message(&text))) {
        Ok(Some(message)) if !message.is_empty() => {
            ws.git.pending_ai_commit_text = Some((target_repo, message));
            ws.set_info(tr!("agents.event_ui.ai_commit_message_ready"));
        }
        Ok(_) => {
            ws.set_error(tr!(
                "agents.event_ui.agent_returned_an_empty_commit_message"
            ));
        }
        Err(EphemeralFailure::Error(err)) => {
            ws.set_error(tr!("agents.event_ui.commit_message_agent_failed", err));
        }
        Err(EphemeralFailure::Exited) => {
            ws.set_error(tr!("agents.event_ui.commit_message_agent_exited_before"));
        }
    }
    cx.notify();
}

/// The open windows that show the project at `canonical_cwd`.
fn attached_windows(canonical_cwd: &Path, cx: &App) -> Vec<OpenWindow> {
    cx.try_global::<AgentRegistry>()
        .and_then(|registry| registry.workspaces.get(canonical_cwd))
        .map_or_default(|rt| open_windows_with_ids(cx, &rt.attached_windows))
}

fn update_chat_ui_in_windows(
    canonical_cwd: &Path,
    chat_id: &str,
    cx: &mut App,
    mut f: impl FnMut(&mut SessionViewUi) -> bool,
) -> bool {
    let mut any = false;
    for window in attached_windows(canonical_cwd, cx) {
        any |= window
            .update(cx, |ws, _, cx| {
                ws.chat().update_agent_state(cx, |agents| {
                    agents.ui_by_chat.get_mut(chat_id).is_some_and(&mut f)
                })
            })
            .unwrap_or(false);
    }
    any
}

fn broadcast_status_notice(success: bool, message: &str, cx: &mut App) {
    for window in open_windows(cx) {
        window.update(cx, |ws, _, cx| {
            if success {
                ws.set_info(message.to_owned());
            } else {
                ws.set_error(message.to_owned());
            }
            cx.notify();
        });
    }
}

fn refresh_git_in_open_window(canonical_cwd: &Path, cx: &mut App) -> bool {
    let windows = attached_windows(canonical_cwd, cx);
    let Some(window) = windows.first() else {
        return false;
    };
    window.update(cx, |ws, window, cx| ws.refresh_git_async(window, cx));
    true
}

fn select_chat_in_attached_windows(canonical_cwd: &Path, chat_id: &str, cx: &mut App) {
    for window in attached_windows(canonical_cwd, cx) {
        window.update(cx, |ws, _, cx| {
            ws.chat().update_agent_state(cx, |agents| {
                agents.active_chat_id = Some(chat_id.to_owned());
                agents.show_archive_drawer = false;
            });
            ws.agent_panel.update(
                cx,
                crate::agent_panel::AgentPanelView::close_archive_preview,
            );
            cx.notify();
        });
    }
}

fn pin_windows_timeline_to_bottom(canonical_cwd: &Path, chat_id: &str, cx: &mut App) {
    for window in attached_windows(canonical_cwd, cx) {
        window.update(cx, |ws, _, cx| {
            if let Some(ui) = ws.chat().agent_state(cx).ui_by_chat.get(chat_id) {
                ui.pin_timeline_to_bottom();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::agent_registry::sanitize_ai_commit_message;

    #[test]
    fn trims_commit_message_and_removes_a_markdown_fence() {
        assert_eq!(
            sanitize_ai_commit_message("  Keep chat state\n"),
            "Keep chat state"
        );
        assert_eq!(
            sanitize_ai_commit_message("```text\nKeep chat state\n\nExplain the transition\n```"),
            "Keep chat state\n\nExplain the transition"
        );
        assert_eq!(sanitize_ai_commit_message("```\n```"), "");
    }
}
