//! Deterministic session transitions driven by hub events.
//!
//! The workspace applies the returned effects after updating the session data.

mod background;
#[cfg(test)]
mod tests;

use crate::context::Clock;
use crate::words::{ChatError, ChatText};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use creso_agents::{
    AgentEvent, AgentPlan, AgentRunState, ApprovalMode, ChatMessageRole, LocalSessionId,
    PermissionOptionKind, PermissionRequest, PlanDecision, PlanTodo, ProviderId, ToolCallInfo,
    clamp_chat_title, place_in_launch_message,
};

use self::background::{apply_autonomous_turn, background_effect, settle_out_of_turn};
use super::state::{AgentSessionState, PlanHandoff, SuggestionWindow};

#[derive(Debug)]
pub enum Effect {
    None,
    Connected,
    TitleChanged,
    WaitForApproval,
    Approve {
        request_id: String,
        option_id: String,
    },
    AccountUpdated,
    /// The agent started a turn on its own.
    TurnStarted,
    /// The agent started the turn of a wake-up the user cancelled: stop it.
    StopCancelledWakeup,
    /// Background tasks or the scheduled wake-up changed.
    BackgroundChanged,
    TurnCompleted {
        stop_reason: Option<String>,
        outcome: TurnOutcome,
    },
    Error(ChatError),
    Exited,
    /// The agent answered a steered message; `requeued` when it went back to the queue.
    SteerFinished {
        requeued: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnOutcome {
    Finished,
    WaitingForPlan,
    CloseEphemeral,
}

pub const fn event_session_id(event: &AgentEvent) -> LocalSessionId {
    match *event {
        AgentEvent::Connected { local_id, .. }
        | AgentEvent::TitleUpdated { local_id, .. }
        | AgentEvent::TextDelta { local_id, .. }
        | AgentEvent::ThinkingDelta { local_id, .. }
        | AgentEvent::ToolCallUpdated { local_id, .. }
        | AgentEvent::PermissionRequested { local_id, .. }
        | AgentEvent::PlanRequested { local_id, .. }
        | AgentEvent::TodosUpdated { local_id, .. }
        | AgentEvent::AcpPlanUpdated { local_id, .. }
        | AgentEvent::ConfigOptionsUpdated { local_id, .. }
        | AgentEvent::CommandsUpdated { local_id, .. }
        | AgentEvent::PromptSuggestionsUpdated { local_id, .. }
        | AgentEvent::UsageUpdated { local_id, .. }
        | AgentEvent::AccountUpdated { local_id, .. }
        | AgentEvent::CodexCheckpointRecorded { local_id, .. }
        | AgentEvent::AutonomousTurnStarted { local_id, .. }
        | AgentEvent::BackgroundTaskUpdated { local_id, .. }
        | AgentEvent::WakeupChanged { local_id, .. }
        | AgentEvent::TurnCompleted { local_id, .. }
        | AgentEvent::SteerFinished { local_id, .. }
        | AgentEvent::Error { local_id, .. }
        | AgentEvent::Exited { local_id, .. } => local_id,
    }
}

pub fn reduce_agent_event(
    session: Option<&mut AgentSessionState>,
    event: AgentEvent,
    approval_mode: ApprovalMode,
    fallback_cwd: Option<&Path>,
    clock: Clock,
) -> Effect {
    let now = clock.now;
    match event {
        AgentEvent::PermissionRequested { request, .. } => {
            reduce_permission(session, request, approval_mode, fallback_cwd)
        }
        AgentEvent::PlanRequested { plan, .. } => {
            if let Some(session) = session {
                apply_plan_request(session, plan);
            }
            Effect::WaitForApproval
        }
        AgentEvent::TurnCompleted { stop_reason, .. } => {
            let cancelled = is_cancel_reason(stop_reason.as_deref());
            let outcome = session.map_or(TurnOutcome::Finished, |session| {
                if !cancelled {
                    session.mark_answer();
                }
                let outcome = finish_turn(session, now, cancelled);
                if cancelled {
                    note_user_stop(session);
                }
                outcome
            });
            Effect::TurnCompleted {
                stop_reason,
                outcome,
            }
        }
        AgentEvent::Error { message, .. } => {
            let error = ChatError::Message(message);
            if let Some(session) = session {
                session.run_state = AgentRunState::Error;
                session.turn_started_at = None;
                session.last_error = Some(error.clone());
                session.clear_prompt_suggestion();
            }
            Effect::Error(error)
        }
        AgentEvent::AutonomousTurnStarted { cause, .. } => session
            .map_or(Effect::None, |session| {
                apply_autonomous_turn(session, &cause, clock)
            }),
        AgentEvent::BackgroundTaskUpdated { task, .. } => session.map_or(Effect::None, |session| {
            background_effect(session.background.apply_task(task))
        }),
        AgentEvent::WakeupChanged { change, .. } => session.map_or(Effect::None, |session| {
            background_effect(session.background.apply_wakeup(change))
        }),
        other => session.map_or(Effect::None, |session| {
            reduce_session_update(session, other)
        }),
    }
}

fn reduce_session_update(session: &mut AgentSessionState, event: AgentEvent) -> Effect {
    let out_of_turn = session.run_state == AgentRunState::Idle
        && matches!(
            event,
            AgentEvent::TextDelta { .. }
                | AgentEvent::ThinkingDelta { .. }
                | AgentEvent::ToolCallUpdated { .. }
        );
    let effect = reduce_update(session, event);
    if out_of_turn {
        return settle_out_of_turn(session);
    }
    effect
}

fn apply_connected(session: &mut AgentSessionState, event: AgentEvent) -> Effect {
    let AgentEvent::Connected {
        remote_session_id,
        models,
        config_options,
        account_label,
        supports_images,
        supports_steering,
        resume_failed,
        ..
    } = event
    else {
        return Effect::None;
    };
    if let Some(previous) = resume_failed {
        session.note_failed_resume(previous);
    }
    session.supports_images = Some(supports_images);
    session.supports_steering = supports_steering;
    session.remote_session_id = Some(remote_session_id);
    session.models = models.into();
    session.config_options = config_options.into();
    session.sync_selected_model_from_options();
    if account_label.is_some() {
        session.account_label = account_label;
    }
    session.turn_started_at = None;
    session.run_state = AgentRunState::Idle;
    Effect::Connected
}

fn reduce_update(session: &mut AgentSessionState, event: AgentEvent) -> Effect {
    match event {
        event @ AgentEvent::Connected { .. } => apply_connected(session, event),
        AgentEvent::TitleUpdated {
            remote_session_id,
            title,
            ..
        } => apply_title_update(session, &remote_session_id, &title),
        AgentEvent::TextDelta { delta, .. } => {
            apply_text_delta(session, &delta);
            Effect::None
        }
        AgentEvent::ThinkingDelta { delta, .. } => {
            mark_text_break(session);
            begin_writing(session);
            session.messages.append_thinking(&delta);
            Effect::None
        }
        AgentEvent::ToolCallUpdated { tool_call, .. } => {
            apply_tool_call(session, tool_call);
            Effect::None
        }
        AgentEvent::TodosUpdated { todos, merge, .. } => {
            apply_todos(session, todos, merge);
            Effect::None
        }
        AgentEvent::AcpPlanUpdated { todos, .. } => {
            apply_acp_plan(session, todos);
            Effect::None
        }
        AgentEvent::ConfigOptionsUpdated { options, .. } => {
            session.config_options = options.into();
            session.sync_selected_model_from_options();
            Effect::None
        }
        AgentEvent::CommandsUpdated { commands, .. } => {
            if session.commands.as_ref() != Some(&commands) {
                session.commands = Some(commands);
            }
            Effect::None
        }
        AgentEvent::PromptSuggestionsUpdated { suggestion, .. } => {
            session.apply_prompt_suggestion(suggestion);
            Effect::None
        }
        AgentEvent::UsageUpdated { usage, .. } => {
            session.usage = usage;
            Effect::None
        }
        AgentEvent::AccountUpdated {
            account_label,
            usage,
            ..
        } => {
            session.account_label = account_label;
            session.usage = usage;
            Effect::AccountUpdated
        }
        AgentEvent::CodexCheckpointRecorded { checkpoint, .. } => {
            if let Some(prompt) = session.turn_prompt_mut() {
                prompt.checkpoint = Some(checkpoint);
            }
            Effect::None
        }
        AgentEvent::SteerFinished {
            prompt_id, outcome, ..
        } => Effect::SteerFinished {
            requeued: session.finish_steer(prompt_id, outcome),
        },
        AgentEvent::Exited { .. } => {
            mark_exited(session);
            Effect::Exited
        }
        AgentEvent::AutonomousTurnStarted { .. }
        | AgentEvent::BackgroundTaskUpdated { .. }
        | AgentEvent::WakeupChanged { .. }
        | AgentEvent::PermissionRequested { .. }
        | AgentEvent::PlanRequested { .. }
        | AgentEvent::TurnCompleted { .. }
        | AgentEvent::Error { .. } => Effect::None,
    }
}

fn reduce_permission(
    session: Option<&mut AgentSessionState>,
    request: PermissionRequest,
    mode: ApprovalMode,
    fallback_cwd: Option<&Path>,
) -> Effect {
    // Only writable delegated sessions may ask the parent for permission.
    if session.as_deref().is_some_and(|session| {
        session.ephemeral
            && session
                .delegation
                .child
                .as_ref()
                .is_none_or(|link| link.read_only)
    }) {
        return match pick_reject_option(&request) {
            Some(option_id) => Effect::Approve {
                request_id: request.request_id,
                option_id,
            },
            // Without a way to refuse, neither approve nor leave an invisible prompt
            // waiting: fail the request so the registry discards the hidden session.
            None => Effect::Error(ChatError::ToolRefused),
        };
    }
    let cwd = session
        .as_deref()
        .map(|session| session.cwd.as_path())
        .or(fallback_cwd);
    let builtin_mcp_attached = session
        .as_deref()
        .is_some_and(|session| session.mcp.builtin_attached);
    if request.can_auto_approve_with_builtin_mcp(mode, cwd, builtin_mcp_attached)
        && let Some(option_id) = request.auto_approve_option()
    {
        return Effect::Approve {
            request_id: request.request_id,
            option_id,
        };
    }
    if let Some(session) = session {
        if let Some(option_id) = session.allow_unasked(&request) {
            return Effect::Approve {
                request_id: request.request_id,
                option_id,
            };
        }
        session.clear_prompt_suggestion();
        session.ask_permission(request);
    }
    Effect::WaitForApproval
}

fn apply_text_delta(session: &mut AgentSessionState, delta: &str) {
    let needs_break = session.text_needs_break;
    begin_writing(session);
    let text = session
        .messages
        .last()
        .map_or("", |last| last.text.as_str());
    if needs_break
        && !text.is_empty()
        && !text.ends_with('\n')
        && !delta.starts_with('\n')
        && !delta.starts_with(['.', ',', ';', ':', '!', '?', ')'])
    {
        session.messages.append_text("\n\n");
    }
    let written = (session.messages.last()).map_or(0, |last| last.text.len());
    session.answer.text_follows(written, delta);
    session.messages.append_text(delta);
    session.text_needs_break = false;
}

/// Makes sure the agent works on a reply. Touches nothing while it does, so streaming text counts
/// as nothing but added text.
fn begin_writing(session: &mut AgentSessionState) {
    if session.run_state != AgentRunState::Working {
        session.run_state = AgentRunState::Working;
    }
    if session.prompt_suggestion.is_some()
        || session.prompt_suggestions.window != SuggestionWindow::Closed
    {
        session.clear_prompt_suggestion();
    }
    if !session.is_writing() {
        session.ensure_streaming_assistant();
    }
}

fn mark_text_break(session: &mut AgentSessionState) {
    if session
        .messages
        .last()
        .is_some_and(|m| m.is_streaming && !m.text.is_empty())
    {
        session.text_needs_break = true;
    }
}

fn apply_plan_request(session: &mut AgentSessionState, plan: AgentPlan) {
    if let Some(message) = session.ensure_streaming_assistant() {
        message.plan = Some(plan.clone());
    }
    session.pending_plan = Some(plan);
    session.plan_handoff = PlanHandoff::None;
    session.clear_prompt_suggestion();
    session.run_state = AgentRunState::WaitingForApproval;
}

fn apply_acp_plan(session: &mut AgentSessionState, todos: Vec<PlanTodo>) {
    let message = if todos.is_empty() {
        session.last_message_mut()
    } else {
        session.ensure_streaming_assistant()
    };
    if let Some(message) = message
        && message
            .plan
            .as_ref()
            .is_none_or(|plan| plan.decision == PlanDecision::Informational)
    {
        message.plan = (!todos.is_empty()).then_some(AgentPlan {
            request_id: String::new(),
            tool_call_id: String::new(),
            name: Some(ChatText::Tasks.text()),
            overview: None,
            plan_markdown: String::new(),
            todos,
            phases: Vec::new(),
            decision: PlanDecision::Informational,
        });
    }
}

fn apply_todos(session: &mut AgentSessionState, todos: Vec<PlanTodo>, merge: bool) {
    let Some(plan) = session
        .messages
        .iter_mut()
        .rev()
        .find(|m| m.plan.is_some())
        .and_then(|m| Arc::make_mut(m).plan.as_mut())
    else {
        return;
    };
    if merge {
        for incoming in todos {
            if let Some(existing) = plan.todos.iter_mut().find(|todo| todo.id == incoming.id) {
                *existing = incoming;
            } else {
                plan.todos.push(incoming);
            }
        }
    } else {
        plan.todos = todos;
    }
    let todos = plan.todos.clone();
    if let Some(pending) = session.pending_plan.as_mut() {
        pending.todos = todos;
    }
}

fn apply_tool_call(session: &mut AgentSessionState, incoming: ToolCallInfo) {
    // Codex and Grok are not known to report an end after every start.
    if !matches!(session.provider, ProviderId::Codex | ProviderId::Grok) {
        session.background.observe_subagent(&incoming);
    }
    mark_text_break(session);
    // A tool that ran when a message was steered in stays above that message.
    if let Some(existing) = session.steered_turn_tool_call(&incoming.call_id) {
        merge_tool_call(existing, incoming);
        return;
    }
    let Some(incoming) = place_in_launch_message(&mut session.messages, incoming) else {
        return;
    };
    let Some(message) = session.ensure_streaming_assistant() else {
        return;
    };
    if let Some(existing) = message
        .tool_calls
        .iter_mut()
        .find(|tool| tool.call_id == incoming.call_id)
    {
        merge_tool_call(existing, incoming);
    } else {
        message.tool_calls.push(incoming.into_new_call());
        session.answer.tool_ran();
    }
}

fn merge_tool_call(existing: &mut ToolCallInfo, incoming: ToolCallInfo) {
    existing.merge_update(incoming);
}

fn finish_turn(session: &mut AgentSessionState, now: Instant, cancelled: bool) -> TurnOutcome {
    if let Some(last) = session.messages.last_mut().filter(|last| last.is_streaming) {
        Arc::make_mut(last).is_streaming = false;
    }
    session.clear_permissions();
    session.text_needs_break = false;
    session.autonomous_notice = None;
    session.steered_turn = None;
    session.turn_stopped = false;
    session.setup.turn_ended();

    let outcome = if session.pending_plan.is_some() {
        if !session.ephemeral {
            session.plan_handoff = PlanHandoff::TurnEndedWhilePending;
            session.run_state = AgentRunState::WaitingForApproval;
            session.clear_prompt_suggestion();
            return TurnOutcome::WaitingForPlan;
        }
        // Background commit turns cannot wait on plan approval.
        session.pending_plan = None;
        session.plan_handoff = PlanHandoff::None;
        TurnOutcome::CloseEphemeral
    } else {
        TurnOutcome::Finished
    };
    if let Some(started) = session.turn_started_at.take() {
        session.last_turn_duration = Some(now.saturating_duration_since(started));
    }
    if session.run_state != AgentRunState::Error {
        session.run_state = AgentRunState::Idle;
    }
    if outcome == TurnOutcome::Finished
        && !cancelled
        && session.run_state == AgentRunState::Idle
        && !session.ephemeral
        && !session.full_auto
        && session.prompt_queue.is_empty()
        && session.pending_steers.is_empty()
    {
        session.prompt_suggestions.window = SuggestionWindow::Open(now);
    } else {
        session.clear_prompt_suggestion();
    }
    outcome
}

/// Whether a protocol stop reason means the turn was cancelled or interrupted.
pub fn is_cancel_reason(stop_reason: Option<&str>) -> bool {
    stop_reason.is_some_and(|reason| {
        ["cancelled", "canceled", "interrupted"]
            .iter()
            .any(|known| reason.eq_ignore_ascii_case(known))
    })
}

/// Records a user stop in the chat so it stays visible after reopening it.
fn note_user_stop(session: &mut AgentSessionState) {
    let already_noted = session.messages.last().is_some_and(|last| {
        last.role == ChatMessageRole::System && session.stop_notice == Some(last.id)
    });
    if session.ephemeral || session.messages.is_empty() || already_noted {
        return;
    }
    session.push_message(
        ChatMessageRole::System,
        ChatText::StoppedByUser.text(),
        Vec::new(),
        false,
    );
    session.stop_notice = session.messages.last().map(|notice| notice.id);
}

pub(crate) fn mark_exited(session: &mut AgentSessionState) {
    session.hub_connected = false;
    session.end_of_agent();
    session.settle_model_restart();
    session.send_now = None;
    session.end_background_work();
    session.autonomous_notice = None;
    // The CLI that would answer pending steers is gone: send them as normal prompts later.
    session.requeue_pending_steers();
    session.steered_turn = None;
    if let Some(last) = session.messages.last_mut().filter(|last| {
        last.is_streaming
            || last
                .plan
                .as_ref()
                .is_some_and(|p| p.decision == PlanDecision::Pending)
    }) {
        let last = Arc::make_mut(last);
        last.is_streaming = false;
        if let Some(plan) = last.plan.as_mut()
            && plan.decision == PlanDecision::Pending
        {
            plan.decision = PlanDecision::Cancelled;
        }
    }
    session.clear_permissions();
    session.pending_plan = None;
    session.plan_handoff = PlanHandoff::None;
    session.clear_prompt_suggestion();
    session.turn_started_at = None;
    if session.run_state.is_busy() {
        session.run_state = AgentRunState::Error;
    }
}

fn apply_title_update(
    session: &mut AgentSessionState,
    remote_session_id: &str,
    title: &str,
) -> Effect {
    if session.title_locked {
        return Effect::None;
    }
    let title = clamp_chat_title(title);
    if title.is_empty() {
        return Effect::None;
    }
    if session.remote_session_id.as_deref() == Some(remote_session_id) && session.title != title {
        session.title = title;
        return Effect::TitleChanged;
    }
    Effect::None
}

/// The option that refuses `req` once (or for good when the agent offers nothing else).
pub(super) fn pick_reject_option(req: &PermissionRequest) -> Option<String> {
    [
        PermissionOptionKind::RejectOnce,
        PermissionOptionKind::RejectAlways,
    ]
    .into_iter()
    .find_map(|kind| req.options.iter().find(|option| option.kind == kind))
    .map(|option| option.option_id.clone())
}
