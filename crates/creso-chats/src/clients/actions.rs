//! Carrying out what a client does with one chat.

use std::path::Path;

use creso_agents::{ContextAttachment, LocalSessionId, RewindPlan};
use creso_chats_client::protocol::{Answer, ChatAction, RewindTurns, RewoundPrompt, SendMode};
use creso_extension_api::targets::{Phase, Status};

use super::commands::{Now, done, find};
use super::{Asker, client};
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::account_switch::AccountSwitchOutcome;
use crate::context::Cx;
use crate::editors::ReadTerminals as _;
use crate::words::ChatError;

pub(super) fn session<'a>(
    project: &Path,
    id: LocalSessionId,
    cx: &'a Cx<'_>,
) -> Option<&'a AgentSessionState> {
    let registry = cx.try_global::<AgentRegistry>()?;
    registry.workspaces.get(project)?.session(id)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the answer of an action that is done now"
)]
fn nothing(result: Result<(), ChatError>) -> Now {
    Some(result.map(|()| Answer::Nothing))
}

/// The session `action` is for. A chat that is being opened from the archive only answers what its
/// agent asks.
fn find_for(
    project: &Path,
    chat_id: &str,
    action: &ChatAction,
    cx: &Cx<'_>,
) -> Result<LocalSessionId, ChatError> {
    find(project, chat_id, cx).or_else(|error| {
        let answers = matches!(
            action,
            ChatAction::AnswerPermission { .. } | ChatAction::AnswerPlan { .. }
        );
        let registry = cx.try_global::<AgentRegistry>().filter(|_| answers);
        registry
            .and_then(|registry| registry.archive_connection_id(project, chat_id))
            .ok_or(error)
    })
}

pub(super) fn run(
    asker: Asker,
    project: &Path,
    chat_id: &str,
    action: ChatAction,
    cx: &mut Cx<'_>,
) -> Now {
    let id = match find_for(project, chat_id, &action, cx) {
        Ok(id) => id,
        Err(error) => return Some(Err(error)),
    };
    if matches!(action, ChatAction::Connect | ChatAction::Send { .. }) {
        use_terminal(asker, project, id, cx);
    }
    match action {
        ChatAction::Connect => {
            AgentRegistry::ensure_session_connected(project, id, cx);
        }
        ChatAction::Send {
            text,
            attachments,
            mode,
            unasked,
        } => match send(project, id, text, attachments, (mode, unasked), cx) {
            Ok(answer) => {
                asker.answer_saved(project, answer, cx);
                return None;
            }
            Err(error) => return Some(Err(error)),
        },
        ChatAction::SendQueued {
            id: prompt,
            reject_plan,
        } => return Some(send_queued(project, id, prompt, reject_plan, cx)),
        ChatAction::Steer { id: prompt } => {
            let waited = waits(project, id, prompt, cx);
            AgentRegistry::steer_queued_prompt(project, id, prompt, cx);
            let taken = waited && !waits(project, id, prompt, cx);
            return Some(Ok(Answer::Changed(taken)));
        }
        ChatAction::EditQueued {
            id: prompt,
            text,
            attachments,
        } => {
            let edited =
                AgentRegistry::edit_queued_prompt(project, id, prompt, &text, attachments, cx);
            asker.answer_saved(project, Answer::Changed(edited), cx);
            return None;
        }
        ChatAction::HoldQueued { id: prompt, viewer } => {
            hold_queued(asker, viewer, project, chat_id, prompt, cx);
        }
        ChatAction::RemoveQueued { id: prompt } => {
            AgentRegistry::remove_queued_prompt(project, id, prompt, cx);
            if super::drop_held(project, chat_id, prompt, cx) {
                AgentRegistry::dispatch_next_queued_prompt(project, id, cx);
            }
        }
        ChatAction::ClearQueue { keep } => AgentRegistry::clear_queue(project, id, keep, cx),
        ChatAction::ResumeQueue => AgentRegistry::resume_queue(project, id, cx),
        ChatAction::SettleSent { message, again } => {
            AgentRegistry::settle_sent(project, id, message, again, cx);
        }
        ChatAction::SendPlanned { id: prompt } => {
            let sent = AgentRegistry::send_scheduled_prompt_now(project, id, prompt, cx);
            return Some(Ok(Answer::Changed(sent)));
        }
        ChatAction::CancelPlanned { id: prompt } => {
            AgentRegistry::cancel_scheduled(project, id, prompt, cx);
        }
        ChatAction::Stop => {
            let stopped = AgentRegistry::cancel_turn(project, id, cx);
            return nothing(stopped.map_err(ChatError::from));
        }
        ChatAction::AnswerPermission {
            request_id,
            option_id,
        } => {
            return nothing(AgentRegistry::respond_permission(
                project, id, request_id, option_id, cx,
            ));
        }
        ChatAction::AnswerPlan {
            request_id,
            accepted,
            reason,
        } => {
            return nothing(AgentRegistry::respond_plan(
                project,
                id,
                &request_id,
                accepted,
                reason,
                cx,
            ));
        }
        action => return run_settings(asker, project, chat_id, id, action, cx),
    }
    done()
}

/// Everything but messages, turns, and requests.
#[expect(clippy::too_many_lines, reason = "one arm per action")]
fn run_settings(
    asker: Asker,
    project: &Path,
    chat_id: &str,
    id: LocalSessionId,
    action: ChatAction,
    cx: &mut Cx<'_>,
) -> Now {
    match action {
        ChatAction::SetOption {
            option_id,
            value,
            only_chat,
        } => {
            let choice = (option_id, value);
            // A model or a thinking level of a chat without a CLI waits until it connects.
            if !AgentRegistry::choose_option_while_dormant(project, id, &choice, only_chat, cx) {
                let id = AgentRegistry::ensure_session_connected(project, id, cx);
                let set = AgentRegistry::set_option(project, id, choice, only_chat, cx);
                return nothing(set.map_err(ChatError::from));
            }
        }
        ChatAction::OwnApproval { mode } => {
            let set = AgentRegistry::set_own_approval(project, id, mode, cx);
            if set.is_ok() && !cx.global::<super::Clients>().is_terminal(asker.client) {
                AgentRegistry::allow_what_waits(project, id, mode, cx);
            }
            return nothing(set.map_err(ChatError::from));
        }
        ChatAction::PlanMode { plan } => {
            let set = AgentRegistry::set_claude_plan_mode(project, id, plan, cx);
            return nothing(set.map_err(ChatError::from));
        }
        ChatAction::SwitchAccount { profile_id } => {
            let make_active = !cx.global::<super::Clients>().is_terminal(asker.client);
            let switched = AgentRegistry::choose_account(project, id, &profile_id, make_active, cx);
            return Some(switched.map(|outcome| match outcome {
                AccountSwitchOutcome::Unchanged { label } => Answer::Account {
                    label,
                    switched: false,
                },
                AccountSwitchOutcome::Switched { label, .. } => Answer::Account {
                    label,
                    switched: true,
                },
            }));
        }
        ChatAction::SwitchProvider { provider } => {
            return nothing(AgentRegistry::switch_session_provider(
                project, id, provider, cx,
            ));
        }
        ChatAction::UseApiKey { use_key } => {
            AgentRegistry::choose_chat_api_key(project, id, use_key, cx, move |result, cx| {
                asker.answer(result.map(Answer::Changed), cx);
            });
            return None;
        }
        ChatAction::Rename { title } => {
            let renamed = AgentRegistry::rename_chat(project, id, &title, cx);
            return Some(Ok(Answer::Changed(renamed)));
        }
        ChatAction::Mark { marked } => AgentRegistry::set_chat_marked(project, id, marked, cx),
        ChatAction::Delegate { enabled } => {
            AgentRegistry::set_chat_delegation(project, id, enabled, cx);
        }
        ChatAction::SetAttachments { attachments } => {
            AgentRegistry::set_attachments(project, id, attachments, cx);
        }
        ChatAction::BeginPaste { paste } => {
            AgentRegistry::begin_paste(project, id, paste, cx);
            if let Some(client) = client(asker.client, cx) {
                let chat = (project.to_path_buf(), chat_id.to_owned());
                client.late.pastes.insert((chat, paste));
            }
        }
        ChatAction::FinishPaste { paste, image } => {
            if let Some(client) = client(asker.client, cx) {
                let chat = (project.to_path_buf(), chat_id.to_owned());
                client.late.pastes.remove(&(chat, paste));
            }
            let attached = AgentRegistry::finish_paste(project, id, paste, image, cx);
            return Some(Ok(Answer::Changed(attached)));
        }
        ChatAction::BeginRewind => {
            AgentRegistry::begin_rewind(project, id, cx);
            if let Some(client) = client(asker.client, cx) {
                let chat = (project.to_path_buf(), chat_id.to_owned());
                client.late.rewinds.insert(chat);
            }
        }
        ChatAction::RewindAgent(turns) => return rewind(asker, id, turns, cx),
        ChatAction::FinishRewind { from, prompt } => {
            if let Some(client) = client(asker.client, cx) {
                let chat = (project.to_path_buf(), chat_id.to_owned());
                client.late.rewinds.remove(&chat);
            }
            let sent = finish_rewind(project, id, from, prompt, cx);
            asker.answer_saved(project, Answer::Changed(sent), cx);
            return None;
        }
        ChatAction::PreviewRewind { message } => {
            return super::rewind::preview(asker, project, id, message, cx);
        }
        ChatAction::Rewind {
            message,
            preview,
            prompt,
        } => return super::rewind::run(asker, project, id, message, preview, prompt, cx),
        ChatAction::KeepUnsent { text, attachments } => {
            AgentRegistry::keep_unsent_rewind_prompt(project, id, &text, attachments, cx);
        }
        ChatAction::Note { text } => AgentRegistry::add_note(project, id, text, cx),
        ChatAction::StopTask { task_id } => {
            let stops = AgentRegistry::stop_background_task(project, id, task_id, cx);
            return Some(Ok(Answer::Changed(stops)));
        }
        ChatAction::FollowTask { task_id } => {
            let Some(ended) = AgentRegistry::follow_background_task(id, &task_id, cx) else {
                return Some(Err(ChatError::ChatNotOpen));
            };
            cx.spawn(async move |cx| {
                let state = ended.recv().await;
                let state = state.unwrap_or(creso_agents::BackgroundTaskState::Stopped);
                cx.update(|cx| asker.answer(Ok(Answer::TaskEnded(state)), cx));
            })
            .detach();
            return None;
        }
        ChatAction::StopSubagent { call_id } => {
            AgentRegistry::stop_subagent(project, id, &call_id, cx);
        }
        ChatAction::CancelWakeup => AgentRegistry::cancel_wakeup(project, id, cx),
        ChatAction::CancelLimitWait => {
            let cancelled = AgentRegistry::cancel_usage_limit_continue(project, id, cx);
            return Some(Ok(Answer::Changed(cancelled)));
        }
        ChatAction::ReadUsage { only_unknown: true } => AgentRegistry::ensure_usage_probed(id, cx),
        ChatAction::ReadUsage {
            only_unknown: false,
        } => AgentRegistry::refresh_usage(id, cx),
        ChatAction::FolderTrusted => AgentRegistry::folder_trusted(project, id, cx),
        ChatAction::TargetStatus { state, message } => {
            AgentRegistry::target_status(project, id, Status::new(state, message), cx);
        }
        ChatAction::EndTarget => {
            let ended = Status::new(Phase::Ended, String::new());
            AgentRegistry::target_status(project, id, ended, cx);
        }
        // `run` handles all others.
        _ => {}
    }
    done()
}

/// A chat that a terminal starts again runs in the environment of that terminal.
fn use_terminal(asker: Asker, project: &Path, id: LocalSessionId, cx: &mut Cx<'_>) {
    if session(project, id, cx).is_some_and(|chat| !chat.hub_connected)
        && let Some(environment) = cx.terminal_environment(asker.client, project)
    {
        AgentRegistry::use_terminal_environment(project, id, environment, cx);
    }
}

/// Sends a message, or keeps it until its time or the end of the running turn.
fn send(
    project: &Path,
    id: LocalSessionId,
    text: String,
    attachments: Vec<ContextAttachment>,
    (mode, unasked): (SendMode, bool),
    cx: &mut Cx<'_>,
) -> Result<Answer, ChatError> {
    let refused = |id, cx: &Cx<'_>| {
        let error = session(project, id, cx).and_then(|chat| chat.last_error.clone());
        Err(error.unwrap_or(ChatError::NotConnected))
    };
    if session(project, id, cx).is_some_and(AgentSessionState::send_blocked) {
        return Err(ChatError::TargetUnavailable);
    }
    let id = AgentRegistry::ensure_session_connected(project, id, cx);
    if session(project, id, cx).is_none_or(|chat| !chat.hub_connected) {
        return refused(id, cx);
    }
    // An open plan keeps the chat busy: the message is the user's answer to it.
    if session(project, id, cx).is_some_and(|chat| chat.pending_plan.is_some()) {
        AgentRegistry::answer_open_plan(project, id, false, cx)?;
    }
    if let SendMode::At(time) = mode {
        AgentRegistry::plan_prompt(project, id, text, attachments, time, cx);
        return Ok(Answer::Nothing);
    }
    if session(project, id, cx).is_some_and(|chat| chat.run_state.is_busy()) {
        AgentRegistry::queue_prompt(project, id, text, attachments, unasked, cx)
            .ok_or(ChatError::ChatNotOpen)?;
        let queued = session(project, id, cx).filter(|chat| chat.can_steer());
        let queued = queued.and_then(|chat| chat.prompt_queue.iter().last());
        if let Some(prompt) = queued.map(|prompt| prompt.id)
            && mode == SendMode::Steer
        {
            AgentRegistry::steer_queued_prompt(project, id, prompt, cx);
        }
        return Ok(Answer::Nothing);
    }
    if unasked {
        AgentRegistry::next_is_unasked(project, id, cx);
    }
    if !AgentRegistry::dispatch_prompt_now(project, id, &text, &attachments, cx) {
        return refused(id, cx);
    }
    // A message without any leaves what the user collects for the next one.
    if !attachments.is_empty() {
        AgentRegistry::clear_attachments(project, id, cx);
    }
    Ok(Answer::Nothing)
}

/// Sends the waiting message `prompt` now, or as the next one.
fn send_queued(
    project: &Path,
    id: LocalSessionId,
    prompt: u64,
    reject_plan: bool,
    cx: &mut Cx<'_>,
) -> Result<Answer, ChatError> {
    let waited = waits(project, id, prompt, cx);
    AgentRegistry::send_queued_prompt_now(project, id, prompt, reject_plan, cx)?;
    let is_next = session(project, id, cx).is_some_and(|chat| chat.send_now == Some(prompt));
    let taken = waited && (is_next || !waits(project, id, prompt, cx));
    Ok(Answer::Changed(taken))
}

/// Whether the message `prompt` waits in the queue.
fn waits(project: &Path, id: LocalSessionId, prompt: u64, cx: &Cx<'_>) -> bool {
    session(project, id, cx)
        .is_some_and(|chat| chat.prompt_queue.iter().any(|item| item.id == prompt))
}

/// The user edits the waiting message `prompt` in the window `viewer`, or no more.
fn hold_queued(
    asker: Asker,
    viewer: u64,
    project: &Path,
    chat_id: &str,
    prompt: Option<u64>,
    cx: &mut Cx<'_>,
) {
    let Some(client) = client(asker.client, cx) else {
        return;
    };
    let chat = ((project.to_path_buf(), chat_id.to_owned()), viewer);
    let before = client.held.remove(&chat);
    let resume = before.is_some_and(|(_, resume)| resume);
    if let Some(prompt) = prompt {
        client.held.insert(chat, (prompt, resume));
    } else if resume {
        resume_queue(project, chat_id, cx);
    }
}

/// The edit that held back the queue is over.
pub(super) fn resume_queue(project: &Path, chat_id: &str, cx: &mut Cx<'_>) {
    if let Ok(id) = find(project, chat_id, cx) {
        AgentRegistry::dispatch_next_queued_prompt(project, id, cx);
    }
}

/// Ends a rewind and goes on with `prompt`. Returns whether it was sent.
pub(super) fn finish_rewind(
    project: &Path,
    id: LocalSessionId,
    from: Option<u64>,
    prompt: Option<RewoundPrompt>,
    cx: &mut Cx<'_>,
) -> bool {
    AgentRegistry::finish_rewind(project, id, from, cx);
    let sent =
        prompt.is_some_and(|prompt| AgentRegistry::go_on_after_rewind(project, id, prompt, cx));
    // The rewind kept a project open that no window shows any more.
    AgentRegistry::evict_if_unused(project, cx);
    sent
}

fn rewind(asker: Asker, id: LocalSessionId, turns: RewindTurns, cx: &Cx<'_>) -> Now {
    let plan = RewindPlan::of_turns(turns.thread_id, turns.before_turn_id, turns.latest_turn_id);
    let answer = match AgentRegistry::rewind_session(id, plan, cx) {
        Ok(answer) => answer,
        Err(error) => return Some(Err(error.into())),
    };
    cx.spawn(async move |cx| {
        let result = match answer.recv().await {
            Ok(Ok(_)) => Ok(Answer::Nothing),
            Ok(Err(error)) => Err(error.into()),
            Err(_) => Err(ChatError::CliExited),
        };
        cx.update(|cx| asker.answer(result, cx));
    })
    .detach();
    None
}
