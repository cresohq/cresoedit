//! Remote Companion command dispatch and headless Git status probing on [`AgentRegistry`].

use crate::words::ChatError;
use std::path::{Path, PathBuf};

use crate::agent_panel::AgentSessionState;
use crate::context::{Cx, ReadCx};
use creso_agents::LocalSessionId;
use creso_remote::{
    ArchiveRestoreReply, EditQueuedPromptRequest, GitOverviewDto, QueuedPromptEditError,
    RemoteCommand, RespondReply, SchedulePromptError, SendPromptError, git_overview_from_summary,
};
use tracing::warn;

use super::chat_start::ChatStart;
use super::persistence::workspace_dir_exists;
use super::runtime::normalize_workspace_path;
use super::{AgentRegistry, StoreLoadState};
use crate::account_usage::AccountUsageStore;

impl AgentRegistry {
    /// Executes a command originating from a paired mobile Remote Companion client directly
    /// against the global registry without requiring an open desktop window.
    pub fn handle_remote_command(cmd: RemoteCommand, cx: &mut Cx<'_>) {
        if let RemoteCommand::ReadAccountUsage { force, reply } = cmd {
            AccountUsageStore::answer(force, reply, cx);
            return;
        }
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
                RemoteCommand::SendPrompt {
                    reply: Some(reply), ..
                } => reply.respond(Err(SendPromptError::Missing)),
                RemoteCommand::RestoreArchivedChat {
                    reply: Some(reply), ..
                }
                | RemoteCommand::RespondPermission {
                    reply: Some(reply), ..
                }
                | RemoteCommand::RespondPlan {
                    reply: Some(reply), ..
                }
                | RemoteCommand::RespondSetup {
                    reply: Some(reply), ..
                }
                | RemoteCommand::SwitchChatAccount { reply, .. }
                | RemoteCommand::SwitchChatProvider { reply, .. } => {
                    reply.respond(Err(ChatError::ProjectNotFound.text()));
                }
                _ => warn!(workspace_id = %ws_id, "Remote command targeted unknown workspace"),
            }
            return;
        };

        // The phones come back to a new manager before it has read the chats.
        let registry = cx.global::<Self>();
        let runtime = registry.workspaces.get(&cwd);
        if runtime.is_some_and(|runtime| runtime.load_state != StoreLoadState::Loaded) {
            cx.update_global::<Self, _>(|registry, _| registry.early.push((cwd.clone(), cmd)));
            Self::load_workspace_store_async(cwd, cx);
            return;
        }
        Self::dispatch_remote_command(&cwd, cmd, cx);
    }

    /// The chats of `project` are read: does what phones asked for before that.
    pub(super) fn handle_early_commands(project: &Path, cx: &mut Cx<'_>) {
        let commands: Vec<_> = cx.update_global::<Self, _>(|registry, _| {
            let of_project = registry.early.extract_if(.., |(path, _)| path == project);
            of_project.map(|(_, command)| command).collect()
        });
        for command in commands {
            Self::handle_remote_command(command, cx);
        }
    }

    fn dispatch_remote_command(cwd: &Path, cmd: RemoteCommand, cx: &mut Cx<'_>) {
        match cmd {
            RemoteCommand::SendPrompt {
                chat_id,
                prompt,
                images,
                mentions,
                reply,
                ..
            } => Self::handle_remote_prompt_with_attachments(
                cwd, &chat_id, &prompt, images, &mentions, reply, cx,
            ),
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
            RemoteCommand::CancelWakeup { chat_id, .. } => {
                Self::cancel_remote_wakeup(cwd, &chat_id, cx);
            }
            RemoteCommand::CancelUsageLimitContinue { chat_id, .. } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, &chat_id, cx) {
                    let _ = Self::cancel_usage_limit_continue(cwd, local_id, cx);
                }
            }
            RemoteCommand::CancelTurn { chat_id, .. } => {
                Self::cancel_remote_turn(cwd, &chat_id, cx);
            }
            cmd @ (RemoteCommand::RespondPermission { .. }
            | RemoteCommand::RespondPlan { .. }
            | RemoteCommand::RespondSetup { .. }) => {
                Self::dispatch_remote_answer(cwd, cmd, cx);
            }
            RemoteCommand::SetConfigOption {
                chat_id,
                option_id,
                value,
                ..
            } => Self::handle_remote_set_option(cwd, &chat_id, option_id, value, cx),
            cmd @ (RemoteCommand::SwitchChatAccount { .. }
            | RemoteCommand::SwitchChatProvider { .. }) => {
                Self::dispatch_remote_switch(cwd, cmd, cx);
            }
            RemoteCommand::CreateChat {
                provider,
                profile_id,
                model_id,
                initial_prompt,
                thinking,
                ..
            } => {
                let start = ChatStart {
                    model: model_id,
                    thinking,
                    ..ChatStart::default()
                };
                let prompt = initial_prompt.as_deref();
                Self::create_remote_chat(cwd, provider, profile_id.as_deref(), start, prompt, cx);
            }
            RemoteCommand::RestoreArchivedChat { chat_id, reply, .. } => {
                Self::restore_remote_archive(cwd, &chat_id, reply, cx);
            }
            cmd @ (RemoteCommand::ArchiveChat { .. }
            | RemoteCommand::SetChatMarked { .. }
            | RemoteCommand::RenameChat { .. }) => Self::dispatch_remote_list_command(cwd, cmd, cx),
            RemoteCommand::ListProviderModels {
                provider, reply, ..
            } => Self::reply_provider_models(cwd, provider, reply, cx),
            RemoteCommand::ListPromptCommands { chat_id, reply, .. } => {
                Self::reply_prompt_commands(cwd, &chat_id, reply, cx);
            }
            RemoteCommand::RefreshGit { .. } => {
                Self::refresh_headless_git_async(cwd.to_path_buf(), cx);
            }
            // They need no workspace or belong to the editor: answered before this.
            RemoteCommand::PilotControl { .. }
            | RemoteCommand::Routine { .. }
            | RemoteCommand::FindFiles { .. }
            | RemoteCommand::ReadAccountUsage { .. }
            | RemoteCommand::OpenLiveCall(_)
            | RemoteCommand::OpenComputer(_)
            | RemoteCommand::Connect(_)
            | RemoteCommand::Dictate { .. }
            | RemoteCommand::ReadAloud(_) => {}
        }
    }

    fn cancel_remote_turn(cwd: &Path, chat_id: &str, cx: &mut Cx<'_>) {
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) {
            // A turn that is over already needs no end.
            let _ = Self::cancel_turn(cwd, local_id, cx);
        }
    }

    /// Gives the user's answer to a question of the agent.
    fn dispatch_remote_answer(cwd: &Path, cmd: RemoteCommand, cx: &mut Cx<'_>) {
        match cmd {
            RemoteCommand::RespondPermission {
                chat_id,
                request_id,
                option_id,
                reply,
                ..
            } => Self::answer_remote(cwd, &chat_id, reply, cx, |local_id, cx| {
                Self::respond_permission(cwd, local_id, request_id, option_id, cx)
            }),
            RemoteCommand::RespondPlan {
                chat_id,
                request_id,
                accepted,
                reason,
                reply,
                ..
            } => {
                let reason = reason.filter(|reason| !accepted && !reason.trim().is_empty());
                Self::answer_remote_plan(cwd, &chat_id, request_id, accepted, reason, reply, cx);
            }
            RemoteCommand::RespondSetup {
                chat_id,
                answer,
                reply,
                ..
            } => Self::answer_remote_setup(cwd, &chat_id, answer, reply, cx),
            other => warn!(?other, "Not an answer to an agent"),
        }
    }

    /// Runs what a chat offers in the phone's list.
    fn dispatch_remote_list_command(cwd: &Path, cmd: RemoteCommand, cx: &mut Cx<'_>) {
        match cmd {
            RemoteCommand::ArchiveChat { chat_id, .. } => {
                Self::archive_remote_chat(cwd, &chat_id, cx);
            }
            RemoteCommand::SetChatMarked {
                chat_id, marked, ..
            } => Self::mark_remote_chat(cwd, &chat_id, marked, cx),
            RemoteCommand::RenameChat { chat_id, title, .. } => {
                Self::rename_remote_chat(cwd, &chat_id, &title, cx);
            }
            other => warn!(?other, "Not a command of the chat list"),
        }
    }

    /// Runs the commands that act on a chat's queued and scheduled prompts.
    fn dispatch_remote_queue_command(cwd: &Path, cmd: RemoteCommand, cx: &mut Cx<'_>) {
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

    /// Runs `answer` for the chat `chat_id` and tells the phone whether its request was open.
    fn answer_remote(
        cwd: &Path,
        chat_id: &str,
        reply: Option<RespondReply>,
        cx: &mut Cx<'_>,
        answer: impl FnOnce(LocalSessionId, &mut Cx<'_>) -> Result<(), ChatError>,
    ) {
        let result = Self::find_local_id_by_chat_id(cwd, chat_id, cx)
            .ok_or(ChatError::ChatNotOpen)
            .and_then(|local_id| answer(local_id, cx));
        if let Err(err) = &result {
            warn!(%err, chat_id, "Remote answer refused");
        }
        if let Some(reply) = reply {
            reply.respond(result.map_err(|err| err.text()));
        }
    }

    /// Answers a plan and tells the phone whether that worked: with a `reason`, whether the agent
    /// gets it.
    fn answer_remote_plan(
        cwd: &Path,
        chat_id: &str,
        request_id: String,
        accepted: bool,
        reason: Option<String>,
        reply: Option<RespondReply>,
        cx: &mut Cx<'_>,
    ) {
        let Some(reason) = reason else {
            return Self::answer_remote(cwd, chat_id, reply, cx, |local_id, cx| {
                Self::respond_plan(cwd, local_id, &request_id, accepted, None, cx)
            });
        };
        let chat = chat_id.to_owned();
        let answered = move |result: Result<(), ChatError>| {
            if let Err(err) = &result {
                warn!(%err, chat_id = %chat, "Remote answer refused");
            }
            if let Some(reply) = reply {
                reply.respond(result.map_err(|err| err.text()));
            }
        };
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            return answered(Err(ChatError::ChatNotOpen));
        };
        Self::reject_plan_with_reason(cwd, local_id, request_id, &reason, Box::new(answered), cx);
    }

    fn rename_remote_chat(cwd: &Path, chat_id: &str, title: &str, cx: &mut Cx<'_>) {
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) {
            Self::rename_chat(cwd, local_id, title, cx);
        }
    }

    fn archive_remote_chat(cwd: &Path, chat_id: &str, cx: &mut Cx<'_>) {
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) {
            let _ = Self::archive_session(cwd, local_id, cx);
        }
    }

    fn restore_remote_archive(
        cwd: &Path,
        chat_id: &str,
        reply: Option<ArchiveRestoreReply>,
        cx: &mut Cx<'_>,
    ) {
        let target = cwd.to_path_buf();
        Self::restore_archived_chat(cwd, chat_id, cx, move |result, cx| {
            match &result {
                Ok(restored_id) => {
                    cx.tell_select(&target, restored_id);
                }
                Err(err) => {
                    warn!(%err, cwd = %target.display(), "Remote archive restore failed");
                }
            }
            if let Some(reply) = reply {
                reply.respond(result.map(|_| ()).map_err(|err| err.text()));
            }
        });
    }

    fn edit_remote_queued_prompt(
        cwd: &Path,
        chat_id: &str,
        prompt_id: u64,
        edit: &EditQueuedPromptRequest,
        cx: &mut Cx<'_>,
    ) -> Result<(), QueuedPromptEditError> {
        let local_id = Self::find_local_id_by_chat_id(cwd, chat_id, cx)
            .ok_or(QueuedPromptEditError::Missing)?;
        Self::with_session_mut(cwd, local_id, cx, |session| {
            apply_queued_edit(session, prompt_id, edit)
        })
        .unwrap_or(Err(QueuedPromptEditError::Missing))
    }

    fn send_remote_queued_prompt_now(
        cwd: &Path,
        chat_id: &str,
        prompt_id: u64,
        allow_plan_rejection: bool,
        cx: &mut Cx<'_>,
    ) {
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx)
            && let Err(err) =
                Self::send_queued_prompt_now(cwd, local_id, prompt_id, allow_plan_rejection, cx)
        {
            warn!(%err, local_id, "Remote send of queued prompt failed");
        }
    }

    fn steer_remote_queued_prompt(cwd: &Path, chat_id: &str, prompt_id: u64, cx: &mut Cx<'_>) {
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
        Self::steer_queued_prompt(cwd, local_id, prompt_id, cx);
    }

    fn send_remote_scheduled_prompt_now(
        cwd: &Path,
        chat_id: &str,
        prompt_id: u64,
        cx: &mut Cx<'_>,
    ) {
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

    fn remove_remote_scheduled_prompt(cwd: &Path, chat_id: &str, prompt_id: u64, cx: &mut Cx<'_>) {
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            return;
        };
        Self::cancel_scheduled(cwd, local_id, Some(prompt_id), cx);
    }

    /// Cancel one scheduled prompt or clear the entire queue, then checkpoint the chat.
    pub fn cancel_scheduled(
        cwd: &Path,
        local_id: LocalSessionId,
        id: Option<u64>,
        cx: &mut Cx<'_>,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            let runtime = reg.workspaces.get_mut(&canonical);
            if runtime.is_some_and(|rt| rt.cancel_scheduled(local_id, id)) {
                reg.persist_live_session_inner(&canonical, local_id, cx);
            }
        });
    }

    /// Runs a lightweight background Git status probe for a headless workspace.
    pub fn refresh_headless_git_async(canonical_cwd: PathBuf, cx: &mut Cx<'_>) {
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
                .spawn(async move {
                    let exists = workspace_dir_exists(&probe_path);
                    let overview = exists.then(|| probe_git_overview(&probe_path)).flatten();
                    (exists, overview)
                })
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

    pub fn find_local_id_by_chat_id(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &ReadCx<'_>,
    ) -> Option<LocalSessionId> {
        cx.global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .map(|s| s.local_id)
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
        |repo| {
            repo.status()
                .inspect_err(|err| tracing::debug!(%err, "Could not read the state of a workspace"))
                .ok()
                .map(|s| git_overview_from_summary(&s))
        },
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
        | RemoteCommand::CancelWakeup { workspace_id, .. }
        | RemoteCommand::CancelUsageLimitContinue { workspace_id, .. }
        | RemoteCommand::CancelTurn { workspace_id, .. }
        | RemoteCommand::RespondPermission { workspace_id, .. }
        | RemoteCommand::RespondPlan { workspace_id, .. }
        | RemoteCommand::RespondSetup { workspace_id, .. }
        | RemoteCommand::SetConfigOption { workspace_id, .. }
        | RemoteCommand::SwitchChatAccount { workspace_id, .. }
        | RemoteCommand::SwitchChatProvider { workspace_id, .. }
        | RemoteCommand::CreateChat { workspace_id, .. }
        | RemoteCommand::ListProviderModels { workspace_id, .. }
        | RemoteCommand::RestoreArchivedChat { workspace_id, .. }
        | RemoteCommand::ArchiveChat { workspace_id, .. }
        | RemoteCommand::SetChatMarked { workspace_id, .. }
        | RemoteCommand::RenameChat { workspace_id, .. }
        | RemoteCommand::RefreshGit { workspace_id }
        | RemoteCommand::PilotControl { workspace_id, .. }
        | RemoteCommand::ListPromptCommands { workspace_id, .. }
        | RemoteCommand::FindFiles { workspace_id, .. }
        | RemoteCommand::Routine { workspace_id, .. } => workspace_id,
        RemoteCommand::ReadAccountUsage { .. }
        | RemoteCommand::OpenLiveCall(_)
        | RemoteCommand::ReadAloud(_)
        | RemoteCommand::Dictate { .. }
        | RemoteCommand::OpenComputer(_)
        | RemoteCommand::Connect(_) => "",
    }
}

fn apply_queued_edit(
    session: &mut AgentSessionState,
    prompt_id: u64,
    edit: &EditQueuedPromptRequest,
) -> Result<(), QueuedPromptEditError> {
    let sending = session.send_now;
    let queue = &mut session.prompt_queue;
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
        .ok_or(QueuedPromptEditError::Empty)?;
    session.mark_unasked(prompt_id, false);
    Ok(())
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
        let mut session = AgentSessionState::new(
            1,
            "chat".into(),
            "/project".into(),
            creso_agents::ProviderId::Claude,
            None,
            None,
            "Chat".into(),
        );
        let queue = &mut session.prompt_queue;
        let first = queue.enqueue(String::from("Original"), Vec::new());
        let second = queue.enqueue(String::from("Original"), Vec::new());
        let mut edit = EditQueuedPromptRequest {
            original_text: String::from("Original"),
            text: String::from("New text"),
        };
        session.mark_unasked(second, true);
        session.send_now = Some(second);
        assert_eq!(
            apply_queued_edit(&mut session, second, &edit),
            Err(QueuedPromptEditError::Sending)
        );
        assert!(session.unasked_prompts.contains(&second));
        session.send_now = None;
        assert_eq!(apply_queued_edit(&mut session, second, &edit), Ok(()));
        assert_eq!(apply_queued_edit(&mut session, second, &edit), Ok(()));
        assert!(session.unasked_prompts.is_empty());
        edit.text = String::from("Another change");
        assert_eq!(
            apply_queued_edit(&mut session, second, &edit),
            Err(QueuedPromptEditError::Changed)
        );
        edit.text.clear();
        assert_eq!(
            apply_queued_edit(&mut session, first, &edit),
            Err(QueuedPromptEditError::Empty)
        );
        assert_eq!(
            session.prompt_queue.pop_next().map(|item| item.text),
            Some(String::from("Original"))
        );
        assert_eq!(
            apply_queued_edit(&mut session, first, &edit),
            Err(QueuedPromptEditError::Missing)
        );
        assert_eq!(
            session.prompt_queue.pop_next().map(|item| item.text),
            Some(String::from("New text"))
        );
    }
}
