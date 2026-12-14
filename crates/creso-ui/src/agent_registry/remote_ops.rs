//! Remote Companion command dispatch and headless Git status probing on [`AgentRegistry`].

use std::path::{Path, PathBuf};

use creso_agents::{LocalSessionId, PromptQueue};
use creso_remote::{
    ArchiveRestoreReply, EditQueuedPromptRequest, GitOverviewDto, QueuedPromptEditError,
    RemoteCommand, SchedulePromptError, git_overview_from_summary,
};
use gpui_kit::{App, BorrowAppContext};
use tracing::warn;

use super::AgentRegistry;
use super::chat_start::ChatStart;
use super::runtime::normalize_workspace_path;
use crate::app_state::AppState;

impl AgentRegistry {
    /// Executes a command originating from a paired mobile Remote Companion client directly
    /// against the global registry without requiring an open desktop window.
    pub(crate) fn handle_remote_command(cmd: RemoteCommand, cx: &mut App) {
        let ws_id = remote_command_workspace_id(&cmd).to_owned();
        let Some(cwd) = cx
            .try_global::<Self>()
            .and_then(|registry| registry.workspace_path_by_id(&ws_id))
        else {
            match cmd {
                RemoteCommand::EditQueuedPrompt { reply, .. }
                | RemoteCommand::RemoveQueuedPrompt { reply, .. } => {
                    reply.respond_with(|| Err(QueuedPromptEditError::Missing));
                }
                RemoteCommand::SchedulePrompt { reply, .. } => {
                    reply.respond_with(|| Err(SchedulePromptError::Missing));
                }
                RemoteCommand::RestoreArchivedChat {
                    reply: Some(reply), ..
                } => {
                    reply.respond(Err(String::from("Workspace not found.")));
                }
                _ => warn!(workspace_id = %ws_id, "Remote command targeted unknown workspace"),
            }
            return;
        };

        Self::dispatch_remote_command(&cwd, cmd, cx);
    }

    fn dispatch_remote_command(cwd: &Path, cmd: RemoteCommand, cx: &mut App) {
        match cmd {
            RemoteCommand::SendPrompt {
                chat_id, prompt, ..
            } => Self::handle_remote_send_prompt(cwd, &chat_id, &prompt, cx),
            cmd @ (RemoteCommand::EditQueuedPrompt { .. }
            | RemoteCommand::RemoveQueuedPrompt { .. }
            | RemoteCommand::SendQueuedPromptNow { .. }
            | RemoteCommand::SteerQueuedPrompt { .. }
            | RemoteCommand::SchedulePrompt { .. }
            | RemoteCommand::SendScheduledPromptNow { .. }
            | RemoteCommand::RemoveScheduledPrompt { .. }) => {
                Self::dispatch_remote_queue_command(cwd, cmd, cx);
            }
            RemoteCommand::StopBackgroundTask {
                chat_id, task_id, ..
            } => Self::stop_remote_background_task(cwd, &chat_id, task_id, cx),
            RemoteCommand::CancelUsageLimitContinue { chat_id, .. } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, &chat_id, cx) {
                    let _ = Self::cancel_usage_limit_continue(cwd, local_id, cx);
                }
            }
            RemoteCommand::CancelTurn { chat_id, .. } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, &chat_id, cx) {
                    let _ = Self::cancel_turn(cwd, local_id, cx);
                }
            }
            RemoteCommand::RespondPermission {
                chat_id,
                request_id,
                option_id,
                ..
            } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, &chat_id, cx) {
                    let _ = Self::respond_permission(cwd, local_id, request_id, option_id, cx);
                }
            }
            RemoteCommand::RespondPlan {
                chat_id,
                accepted,
                reason,
                ..
            } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, &chat_id, cx) {
                    let _ = Self::respond_plan(cwd, local_id, accepted, reason, cx);
                }
            }
            RemoteCommand::SetConfigOption {
                chat_id,
                option_id,
                value,
                ..
            } => Self::handle_remote_set_option(cwd, &chat_id, option_id, value, cx),
            RemoteCommand::CreateChat {
                provider,
                profile_id,
                model_id,
                initial_prompt,
                thinking,
                ..
            } => {
                let start = ChatStart {
                    target: None,
                    model: model_id,
                    thinking,
                };
                let prompt = initial_prompt.as_deref();
                Self::create_remote_chat(cwd, provider, profile_id.as_deref(), start, prompt, cx);
            }
            RemoteCommand::RestoreArchivedChat { chat_id, reply, .. } => {
                Self::restore_remote_archive(cwd, &chat_id, reply, cx);
            }
            RemoteCommand::ArchiveChat { chat_id, .. } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, &chat_id, cx) {
                    let _ = Self::archive_session(cwd, local_id, cx);
                }
            }
            RemoteCommand::ListProviderModels {
                provider, reply, ..
            } => Self::reply_provider_models(cwd, provider, reply, cx),
            RemoteCommand::RefreshGit { .. } => Self::refresh_git_for_workspace(cwd, cx),
            RemoteCommand::PilotControl { action, .. } => {
                crate::pilot::remote::handle_control(cwd, action, cx);
            }
        }
    }

    /// Runs the commands that act on a chat's queued and scheduled prompts.
    fn dispatch_remote_queue_command(cwd: &Path, cmd: RemoteCommand, cx: &mut App) {
        match cmd {
            RemoteCommand::EditQueuedPrompt {
                chat_id,
                prompt_id,
                edit,
                reply,
                ..
            } => reply.respond_with(|| {
                Self::edit_remote_queued_prompt(cwd, &chat_id, prompt_id, &edit, cx)
            }),
            RemoteCommand::RemoveQueuedPrompt {
                chat_id,
                prompt_id,
                reply,
                ..
            } => reply
                .respond_with(|| Self::remove_remote_queued_prompt(cwd, &chat_id, prompt_id, cx)),
            RemoteCommand::SendQueuedPromptNow {
                chat_id,
                prompt_id,
                allow_plan_rejection,
                ..
            } => Self::send_remote_queued_prompt_now(
                cwd,
                &chat_id,
                prompt_id,
                allow_plan_rejection,
                cx,
            ),
            RemoteCommand::SteerQueuedPrompt {
                chat_id, prompt_id, ..
            } => Self::steer_remote_queued_prompt(cwd, &chat_id, prompt_id, cx),
            RemoteCommand::SchedulePrompt {
                chat_id,
                request,
                reply,
                ..
            } => reply.respond_with(|| Self::schedule_remote_prompt(cwd, &chat_id, &request, cx)),
            RemoteCommand::SendScheduledPromptNow {
                chat_id, prompt_id, ..
            } => Self::send_remote_scheduled_prompt_now(cwd, &chat_id, prompt_id, cx),
            RemoteCommand::RemoveScheduledPrompt {
                chat_id, prompt_id, ..
            } => Self::remove_remote_scheduled_prompt(cwd, &chat_id, prompt_id, cx),
            other => warn!(?other, "Not a queued prompt command"),
        }
    }

    fn restore_remote_archive(
        cwd: &Path,
        chat_id: &str,
        reply: Option<ArchiveRestoreReply>,
        cx: &mut App,
    ) {
        let target = cwd.to_path_buf();
        Self::restore_archived_chat(cwd, chat_id, cx, move |result, cx| {
            match &result {
                Ok(restored_id) => {
                    Self::select_chat_in_attached_windows(&target, restored_id, cx);
                    crate::remote_bridge::sync_all_workspaces_if_needed(false, cx);
                }
                Err(err) => {
                    warn!(%err, cwd = %target.display(), "Remote archive restore failed");
                }
            }
            if let Some(reply) = reply {
                reply.respond(result.map(|_| ()));
            }
        });
    }

    fn edit_remote_queued_prompt(
        cwd: &Path,
        chat_id: &str,
        prompt_id: u64,
        edit: &EditQueuedPromptRequest,
        cx: &mut App,
    ) -> Result<(), QueuedPromptEditError> {
        let local_id = Self::find_local_id_by_chat_id(cwd, chat_id, cx)
            .ok_or(QueuedPromptEditError::Missing)?;
        Self::with_session_mut(cwd, local_id, true, cx, |session| {
            apply_queued_edit(&mut session.prompt_queue, session.send_now, prompt_id, edit)
        })
        .unwrap_or(Err(QueuedPromptEditError::Missing))
    }

    fn send_remote_queued_prompt_now(
        cwd: &Path,
        chat_id: &str,
        prompt_id: u64,
        allow_plan_rejection: bool,
        cx: &mut App,
    ) {
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx)
            && let Err(err) =
                Self::send_queued_prompt_now(cwd, local_id, prompt_id, allow_plan_rejection, cx)
        {
            warn!(%err, local_id, "Remote send of queued prompt failed");
        }
    }

    fn steer_remote_queued_prompt(cwd: &Path, chat_id: &str, prompt_id: u64, cx: &mut App) {
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            return;
        };
        // Leave a message alone while the desktop edits it, so the edit is not lost.
        if Self::window_editing_queue_item(cwd, chat_id, prompt_id, false, cx) {
            warn!(
                local_id,
                prompt_id, "Remote steer skipped: the message is being edited"
            );
            return;
        }
        if let Err(err) = Self::steer_queued_prompt(cwd, local_id, prompt_id, cx) {
            warn!(%err, local_id, "Remote steer of queued prompt failed");
        }
    }

    fn send_remote_scheduled_prompt_now(cwd: &Path, chat_id: &str, prompt_id: u64, cx: &mut App) {
        // Share the desktop path: it honors rewinds and reconnects parked chats before sending.
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx)
            && !Self::send_scheduled_prompt_now(cwd, local_id, prompt_id, cx)
        {
            warn!(
                local_id,
                prompt_id, "Remote send of scheduled prompt was not queued"
            );
        }
    }

    fn remove_remote_scheduled_prompt(cwd: &Path, chat_id: &str, prompt_id: u64, cx: &mut App) {
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            return;
        };
        let removed = Self::with_session_mut(cwd, local_id, false, cx, |session| {
            session.scheduled_prompts.remove(prompt_id).is_some()
        })
        .unwrap_or(false);
        if removed {
            Self::notify_workspace_windows(cwd, cx);
        }
    }

    /// Sends `prompt` to the chat `chat_id` in `cwd`: reconnects it if parked, queues the prompt
    /// while it is busy, and sends it right away otherwise.
    pub(crate) fn handle_remote_send_prompt(cwd: &Path, chat_id: &str, prompt: &str, cx: &mut App) {
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            return;
        };
        let live_id = Self::ensure_session_connected(cwd, local_id, cx);
        let (connected, is_busy, has_plan) = cx
            .global::<Self>()
            .workspaces
            .get(cwd)
            .and_then(|rt| rt.session(live_id))
            .map_or((false, false, false), |s| {
                (
                    s.hub_connected,
                    s.run_state.is_busy(),
                    s.pending_plan.is_some(),
                )
            });
        if has_plan {
            let _ = Self::respond_plan(cwd, live_id, false, None, cx);
        }
        if !connected {
            return;
        }
        if is_busy {
            cx.update_global::<Self, _>(|reg, _| {
                if let Some(rt) = reg.workspaces.get_mut(cwd)
                    && let Some(s) = rt.session_mut(live_id)
                {
                    let id = s.prompt_queue.enqueue(trimmed.to_owned(), Vec::new());
                    if s.full_auto && s.automatic_prompt.is_none() {
                        s.automatic_prompt = Some(id);
                    }
                }
            });
            Self::notify_workspace_windows(cwd, cx);
        } else {
            let _ = Self::dispatch_prompt_now(cwd, live_id, trimmed, &[], cx);
        }
    }

    /// Triggers a Git status refresh: delegates to an open window when one exists, otherwise runs
    /// a lightweight background `creso_git` summary for headless Remote Companion access.
    pub(crate) fn refresh_git_for_workspace(cwd: &Path, cx: &mut App) {
        let canonical_cwd = normalize_workspace_path(cwd);
        if Self::refresh_git_in_open_window(&canonical_cwd, cx) {
            return;
        }
        Self::refresh_headless_git_async(canonical_cwd, cx);
    }

    fn refresh_git_in_open_window(canonical_cwd: &Path, cx: &mut App) -> bool {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return false;
        }
        let attached = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .map_or_default(|rt| rt.attached_windows.clone());
        if attached.is_empty() {
            return false;
        }
        let target = cx
            .global::<AppState>()
            .windows
            .iter()
            .find(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()));
        let Some((handle, weak_ws)) = target else {
            return false;
        };
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(ws) = weak_ws.upgrade() {
                ws.update(cx, |this, cx| {
                    this.refresh_git_async(window, cx);
                });
            }
        });
        true
    }

    /// Runs a lightweight background Git status probe for a headless workspace.
    pub(crate) fn refresh_headless_git_async(canonical_cwd: PathBuf, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let should_start = cx.update_global::<Self, _>(|reg, _| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return false;
            };
            if rt.git_refreshing || !rt.root_dir_exists {
                return false;
            }
            rt.git_refreshing = true;
            true
        });
        if !should_start {
            return;
        }

        let probe_path = canonical_cwd.clone();
        cx.spawn(async move |cx| {
            let (dir_exists, overview) = cx
                .background_executor()
                .spawn(
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "runs on the background executor"
                    )]
                    async move {
                        let exists = probe_path.is_dir();
                        let overview = exists.then(|| probe_git_overview(&probe_path)).flatten();
                        (exists, overview)
                    },
                )
                .await;

            cx.update(|cx| {
                if !cx.has_global::<Self>() {
                    return;
                }
                cx.update_global::<Self, _>(|reg, _| {
                    if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) {
                        rt.git_refreshing = false;
                        rt.root_dir_exists = dir_exists;
                        if let Some(dto) = overview {
                            rt.git_cache = Some(dto);
                        }
                    }
                });
            });
        })
        .detach();
    }

    pub(crate) fn find_local_id_by_chat_id(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &App,
    ) -> Option<LocalSessionId> {
        cx.global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .map(|s| s.local_id)
    }

    pub(super) fn select_chat_in_attached_windows(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &mut App,
    ) {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return;
        }
        let attached = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .map_or_default(|rt| rt.attached_windows.clone());
        if attached.is_empty() {
            return;
        }
        let targets: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        for (handle, weak_ws) in targets {
            let chat_id = chat_id.to_owned();
            let _ = handle.update(cx, |_, _, cx| {
                if let Some(ws) = weak_ws.upgrade() {
                    ws.update(cx, |this, cx| {
                        this.update_agent_state(cx, |agents| agents.active_chat_id = Some(chat_id));
                        this.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
                        this.agent_panel.update(
                            cx,
                            crate::agent_panel::AgentPanelView::close_archive_preview,
                        );
                        cx.notify();
                    });
                }
            });
        }
    }

    pub(super) fn pin_windows_timeline_to_bottom(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &mut App,
    ) {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return;
        }
        let attached = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .map_or_default(|rt| rt.attached_windows.clone());
        if attached.is_empty() {
            return;
        }
        let targets: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        for (handle, weak_ws) in targets {
            let chat_id = chat_id.to_owned();
            let _ = handle.update(cx, |_, _, cx| {
                if let Some(ws) = weak_ws.upgrade() {
                    ws.update(cx, |this, cx| {
                        if let Some(ui) = this.agent_state(cx).ui_by_chat.get(&chat_id) {
                            ui.pin_timeline_to_bottom();
                        }
                    });
                }
            });
        }
    }
}

fn probe_git_overview(probe_path: &Path) -> Option<GitOverviewDto> {
    creso_git::GitRepo::discover(probe_path).map_or_else(
        |_| {
            Some(GitOverviewDto {
                is_repo: false,
                branch: String::new(),
                detached: false,
                upstream: None,
                ahead: 0,
                behind: 0,
                in_merge: false,
                in_rebase: false,
                staged: Vec::new(),
                unstaged: Vec::new(),
                untracked: Vec::new(),
                conflicted: Vec::new(),
            })
        },
        |repo| repo.status().ok().map(|s| git_overview_from_summary(&s)),
    )
}

fn remote_command_workspace_id(cmd: &RemoteCommand) -> &str {
    match cmd {
        RemoteCommand::SendPrompt { workspace_id, .. }
        | RemoteCommand::SendQueuedPromptNow { workspace_id, .. }
        | RemoteCommand::SteerQueuedPrompt { workspace_id, .. }
        | RemoteCommand::EditQueuedPrompt { workspace_id, .. }
        | RemoteCommand::RemoveQueuedPrompt { workspace_id, .. }
        | RemoteCommand::SchedulePrompt { workspace_id, .. }
        | RemoteCommand::SendScheduledPromptNow { workspace_id, .. }
        | RemoteCommand::RemoveScheduledPrompt { workspace_id, .. }
        | RemoteCommand::StopBackgroundTask { workspace_id, .. }
        | RemoteCommand::CancelUsageLimitContinue { workspace_id, .. }
        | RemoteCommand::CancelTurn { workspace_id, .. }
        | RemoteCommand::RespondPermission { workspace_id, .. }
        | RemoteCommand::RespondPlan { workspace_id, .. }
        | RemoteCommand::SetConfigOption { workspace_id, .. }
        | RemoteCommand::CreateChat { workspace_id, .. }
        | RemoteCommand::ListProviderModels { workspace_id, .. }
        | RemoteCommand::RestoreArchivedChat { workspace_id, .. }
        | RemoteCommand::ArchiveChat { workspace_id, .. }
        | RemoteCommand::RefreshGit { workspace_id }
        | RemoteCommand::PilotControl { workspace_id, .. } => workspace_id,
    }
}

fn apply_queued_edit(
    queue: &mut PromptQueue,
    sending: Option<u64>,
    prompt_id: u64,
    edit: &EditQueuedPromptRequest,
) -> Result<(), QueuedPromptEditError> {
    let prompt = queue
        .iter()
        .find(|prompt| prompt.id == prompt_id)
        .ok_or(QueuedPromptEditError::Missing)?;
    if sending == Some(prompt_id) {
        return Err(QueuedPromptEditError::Sending);
    }
    if prompt.text != edit.original_text && prompt.text != edit.text.trim() {
        return Err(QueuedPromptEditError::Changed);
    }
    queue
        .edit_text(prompt_id, &edit.text)
        .then_some(())
        .ok_or(QueuedPromptEditError::Empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steer_commands_are_routed_to_their_workspace() {
        let cmd = RemoteCommand::SteerQueuedPrompt {
            workspace_id: String::from("ws-1"),
            chat_id: String::from("chat-1"),
            prompt_id: 7,
        };
        assert_eq!(remote_command_workspace_id(&cmd), "ws-1");
    }

    #[test]
    fn queued_edits_are_targeted_and_reject_stale_changes() {
        let mut queue = PromptQueue::default();
        let first = queue.enqueue(String::from("Original"), Vec::new());
        let second = queue.enqueue(String::from("Original"), Vec::new());
        let mut edit = EditQueuedPromptRequest {
            original_text: String::from("Original"),
            text: String::from("New text"),
        };
        assert_eq!(
            apply_queued_edit(&mut queue, Some(second), second, &edit),
            Err(QueuedPromptEditError::Sending)
        );
        assert_eq!(apply_queued_edit(&mut queue, None, second, &edit), Ok(()));
        assert_eq!(apply_queued_edit(&mut queue, None, second, &edit), Ok(()));
        edit.text = String::from("Another change");
        assert_eq!(
            apply_queued_edit(&mut queue, None, second, &edit),
            Err(QueuedPromptEditError::Changed)
        );
        edit.text.clear();
        assert_eq!(
            apply_queued_edit(&mut queue, None, first, &edit),
            Err(QueuedPromptEditError::Empty)
        );
        assert_eq!(
            queue.pop_next().map(|item| item.text),
            Some(String::from("Original"))
        );
        assert_eq!(
            apply_queued_edit(&mut queue, None, first, &edit),
            Err(QueuedPromptEditError::Missing)
        );
        assert_eq!(
            queue.pop_next().map(|item| item.text),
            Some(String::from("New text"))
        );
    }
}
