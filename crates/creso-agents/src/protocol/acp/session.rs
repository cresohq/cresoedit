mod claude_mode;
mod load;
mod options;
mod setup;
mod tasks;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use std::time::SystemTime;

use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use tracing::debug;

use super::announced_tools::AnnouncedTools;
use super::background::{
    AsyncTaskTracker, GrokTaskTracker, ShellTaskTracker, TASK_BACKGROUNDED_METHOD,
    TASK_COMPLETED_METHOD, WakeupTracker,
};
use super::mapping::{
    apply_acp_usage, cursor_create_plan_result, cursor_todos_event, extract_usage_payload,
    map_permission_request, map_session_update, parse_cursor_create_plan, parse_plan_todos,
    session_usage_update, todos_to_json,
};
use super::steering::{STEERING_METHOD, steering_outcome, steering_params};
use super::subagents::{Route, SubagentRouter};
use super::transport::spawn;
use crate::claude_mode::ClaudeModeSync;
use crate::credentials::turn_error;
use crate::creso_mcp::delegation::prompt_with_context;
use crate::hub::{SessionCommand, SessionLaunchSpec, format_prompt_with_attachments};
use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::protocol::owner::{ProcessOwner, launch_owned};
use crate::protocol::transport::{SessionInput, multiplex_session_input};
use crate::quota::AcpQuotaRefresher;
use crate::server_chat::ServerChat;
use crate::{
    AgentError, AgentEvent, AgentProfilesConfig, ContextAttachment, LocalSessionId, SteerOutcome,
    UsageSnapshot,
};

use claude_mode::{change_approval_mode, observe_current_mode, resync_claude_mode};
use load::{LoadReplay, STDERR_TAIL_LINES};
use options::{is_outdated_report, set_acp_config_option};
use setup::{SetupFailure, initialize_acp_session};
use tasks::{cancel_acp_turn, finish_task_stop, forward_async_task_event, stop_background_task};

struct AcpSession {
    remote_id: String,
    supports_images: bool,
    supports_steering: bool,
    /// Claude Code's permission mode as set from the approval mode, for Claude chats.
    claude_mode: Option<ClaudeModeSync>,
    /// System instructions for the first message, when the agent takes them no other way.
    first_message_context: Option<String>,
}

#[derive(Default)]
struct AcpEventLoopState {
    pending_permissions: HashMap<String, Value>,
    usage: Arc<Mutex<UsageSnapshot>>,
    quota: AcpQuotaRefresher,
    /// `session/prompt` request IDs whose response has not arrived yet.
    prompts_in_flight: HashSet<u64>,
    /// Background tasks and the turn the agent started on its own.
    async_tasks: AsyncTaskTracker,
    /// Open `ScheduleWakeup` tool calls.
    wakeups: WakeupTracker,
    /// Background shell commands reported on tool calls (Copilot, Qwen Code).
    shell_tasks: ShellTaskTracker,
    /// Grok Build's background shell commands, from its task notifications.
    grok_tasks: GrokTaskTracker,
    /// Task stop request IDs and the task each one stops.
    task_stops: HashMap<u64, String>,
    /// `_session/steering` request IDs and the queue ID of the message each one carries.
    steers: HashMap<u64, u64>,
    /// Subagent launches and the links to their work.
    subagents: SubagentRouter,
    /// The model server the chat runs on: its model picker keeps to the server's models.
    server: Option<ServerChat>,
    /// Claude Code's permission mode, for Claude chats.
    claude_mode: Option<ClaudeModeSync>,
    /// Place of the last answer that listed the options, see [`is_outdated_report`].
    options_at: u64,
    /// MCP tool names of open tool calls, for permission requests that leave them out.
    announced_tools: AnnouncedTools,
    /// Hidden context the next message still has to carry.
    pending_context: Option<String>,
}

/// Runs a complete ACP session lifecycle on a dedicated background thread.
pub(crate) fn run_acp_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    owner: &ProcessOwner,
    cmd_rx: &Receiver<SessionCommand>,
    event_tx: &Sender<AgentEvent>,
) {
    let Ok(server) = crate::server_chat::prepare_or_report(local_id, spec, event_tx) else {
        return;
    };
    let patched = match server
        .as_ref()
        .map(|chat| chat.launch_spec(spec))
        .transpose()
    {
        Ok(patched) => patched,
        Err(err) => return crate::server_chat::report_failure(local_id, &err, event_tx),
    };
    // The settings file next to the patched spec has to outlive the agent.
    let spec = patched.as_ref().map_or(spec, |(patched, _file)| patched);
    let what = format!("{} via ACP", spec.provider.display_name());
    let profile = spec.profile.as_ref();
    let launch = || {
        spawn(
            spec.provider,
            &spec.binary,
            &spec.cwd,
            profile,
            &spec.extra_env,
        )
    };
    if let Some((rpc, incoming_rx)) = launch_owned(owner, local_id, event_tx, &what, launch) {
        serve_acp_session(
            local_id,
            spec,
            &rpc,
            incoming_rx,
            (cmd_rx, server),
            event_tx,
        );
    }
}

/// Opens the session on the launched agent `rpc` and serves it until it closes or exits.
fn serve_acp_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    incoming_rx: Receiver<IncomingRpc>,
    (cmd_rx, server): (&Receiver<SessionCommand>, Option<ServerChat>),
    event_tx: &Sender<AgentEvent>,
) {
    // Read from the start: a restored chat answers the agent and sees it exit while it loads.
    let mux_rx = match multiplex_session_input("acp", local_id, cmd_rx, incoming_rx) {
        Ok(mux_rx) => mux_rx,
        Err(err) => {
            rpc.shutdown();
            return crate::server_chat::report_failure(local_id, &err.into(), event_tx);
        }
    };
    let opened = initialize_acp_session(local_id, spec, rpc, (&mux_rx, server.as_ref()), event_tx);
    let (session, replay) = match opened {
        Ok(opened) => opened,
        Err(failure) => {
            rpc.shutdown();
            if let SetupFailure::Failed { exit_code } = failure
                && !rpc.was_aborted()
            {
                let _ = event_tx.send_blocking(AgentEvent::Exited {
                    local_id,
                    exit_code,
                });
            }
            return;
        }
    };
    let replay = (replay, server);
    run_acp_event_loop(local_id, spec, &session, rpc, replay, &mux_rx, event_tx);
}

/// Handles the backlog of `replay` (what arrived while the session opened) first, then `mux_rx`.
fn run_acp_event_loop(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    session: &AcpSession,
    rpc: &JsonRpcProcess,
    (replay, server): (LoadReplay, Option<ServerChat>),
    mux_rx: &mpsc::Receiver<SessionInput>,
    event_tx: &Sender<AgentEvent>,
) {
    let mut state = AcpEventLoopState {
        pending_permissions: replay.pending_requests,
        server,
        shell_tasks: ShellTaskTracker::for_provider(spec.provider),
        grok_tasks: GrokTaskTracker::for_provider(spec.provider),
        subagents: SubagentRouter::for_provider(spec.provider),
        claude_mode: session.claude_mode.clone(),
        pending_context: session.first_message_context.clone(),
        ..AcpEventLoopState::default()
    };
    state
        .quota
        .refresh(local_id, spec, &state.usage, event_tx, false);
    let mut stderr_tail: Vec<String> = Vec::new();

    let backlog = replay.backlog.into_iter();
    for item in backlog.chain(std::iter::from_fn(|| mux_rx.recv().ok())) {
        match item {
            SessionInput::Command(cmd) => {
                if handle_acp_command(local_id, spec, session, rpc, cmd, &mut state, event_tx) {
                    break;
                }
            }
            SessionInput::Rpc(IncomingRpc::Notification { method, params, at }) => {
                if is_outdated_report(&params, at, state.options_at) {
                    continue;
                }
                handle_acp_notification(
                    local_id,
                    &session.remote_id,
                    &method,
                    &params,
                    &mut state,
                    event_tx,
                );
                resync_claude_mode(local_id, &session.remote_id, rpc, &mut state, event_tx);
            }
            SessionInput::Rpc(IncomingRpc::ServerRequest { id, method, params }) => {
                let completed = (method == "session/request_permission")
                    .then(|| state.announced_tools.complete_permission(&params))
                    .flatten();
                handle_acp_server_request(
                    local_id,
                    id,
                    &method,
                    completed.as_ref().unwrap_or(&params),
                    rpc,
                    &mut state.pending_permissions,
                    event_tx,
                );
            }
            SessionInput::Rpc(IncomingRpc::Response { id, outcome }) => {
                if state.prompts_in_flight.remove(&id) {
                    state.subagents.end_turn();
                    let key_sent =
                        AgentProfilesConfig::sends_api_key(spec.profile.as_ref(), &spec.cwd);
                    let outcome = outcome.map_err(|raw| turn_error(key_sent, spec.provider, raw));
                    finish_acp_prompt_turn(local_id, outcome, &state.usage, event_tx);
                    state
                        .quota
                        .refresh(local_id, spec, &state.usage, event_tx, false);
                } else if let Some(prompt_id) = state.steers.remove(&id) {
                    if let Err(message) = &outcome {
                        debug!(
                            local_id,
                            prompt_id, message, "Agent refused steered message"
                        );
                    }
                    let outcome = steering_outcome(&outcome);
                    let _ = event_tx.send_blocking(AgentEvent::SteerFinished {
                        local_id,
                        prompt_id,
                        outcome,
                    });
                } else if let Some(task_id) = state.task_stops.remove(&id) {
                    finish_task_stop(local_id, &task_id, outcome, &mut state, event_tx);
                }
            }
            SessionInput::Rpc(IncomingRpc::StderrLine(line)) => {
                if stderr_tail.len() >= STDERR_TAIL_LINES {
                    stderr_tail.remove(0);
                }
                stderr_tail.push(line);
            }
            // The hub killed the agent of a closed chat: nothing to report.
            SessionInput::Rpc(IncomingRpc::Exited(_)) if rpc.was_aborted() => break,
            SessionInput::Rpc(IncomingRpc::Exited(code)) => {
                if code.is_some_and(|c| c != 0) && !stderr_tail.is_empty() {
                    let _ = event_tx.send_blocking(AgentEvent::Error {
                        local_id,
                        message: stderr_tail.join("\n"),
                    });
                }
                let _ = event_tx.send_blocking(AgentEvent::Exited {
                    local_id,
                    exit_code: code,
                });
                break;
            }
        }
    }
}

fn handle_acp_command(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    session: &AcpSession,
    rpc: &JsonRpcProcess,
    cmd: SessionCommand,
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) -> bool {
    let remote_session_id = session.remote_id.as_str();
    let pending = &mut state.pending_permissions;
    let Some(cmd) = answer_agent_request(local_id, rpc, cmd, pending, event_tx) else {
        return false;
    };
    match cmd {
        SessionCommand::SendPrompt {
            prompt,
            attachments,
        } => {
            if spec.access == crate::SessionAccess::ReadOnly
                && let Err(error) = claude_mode::require_plan_mode(rpc, remote_session_id)
            {
                report_acp_turn_error(local_id, &error, event_tx);
                return false;
            }
            if let Some(sync) = state.claude_mode.as_mut() {
                sync.new_turn();
            }
            // A slash command cannot carry the context; it then waits for the next message.
            let with_context = state
                .pending_context
                .as_deref()
                .and_then(|context| prompt_with_context(&prompt, context));
            let wire = with_context.as_deref().unwrap_or(&prompt);
            let sent = acp_prompt_content(wire, &attachments, session.supports_images).and_then(
                |content| {
                    rpc.send_ordered(
                        "session/prompt",
                        &json!({ "sessionId": remote_session_id, "prompt": content }),
                    )
                },
            );
            match sent {
                Ok(id) => {
                    if with_context.is_some() {
                        state.pending_context = None;
                    }
                    state.prompts_in_flight.insert(id);
                }
                Err(err) => report_acp_turn_error(local_id, &err, event_tx),
            }
        }
        SessionCommand::SteerPrompt {
            prompt_id,
            prompt,
            attachments,
        } => match send_acp_steer(session, rpc, &prompt, &attachments) {
            Some(id) => _ = state.steers.insert(id, prompt_id),
            None => report_requeued_steer(local_id, prompt_id, event_tx),
        },
        SessionCommand::SetConfigOption { option_id, value } => {
            let target = (local_id, remote_session_id);
            set_acp_config_option(target, rpc, state, (&option_id, &value), event_tx);
        }
        SessionCommand::SetApprovalMode(mode) => {
            change_approval_mode(local_id, remote_session_id, rpc, state, mode, event_tx);
        }
        // Answered above.
        SessionCommand::RespondPermission { .. }
        | SessionCommand::RespondPlan { .. }
        | SessionCommand::SetCodexNetworkAccess(_) => {}
        SessionCommand::CancelTurn => {
            cancel_acp_turn(local_id, remote_session_id, rpc, state, event_tx);
        }
        SessionCommand::StopBackgroundTask { task_id } => {
            stop_background_task(local_id, remote_session_id, rpc, task_id, state, event_tx);
        }
        SessionCommand::Rewind { result, .. } => {
            let _ = result.try_send(Err(AgentError::Protocol(String::from(
                "This agent does not support rewinding",
            ))));
        }
        SessionCommand::RefreshUsage => {
            state
                .quota
                .refresh(local_id, spec, &state.usage, event_tx, true);
        }
        SessionCommand::Close => {
            rpc.shutdown();
            return true;
        }
    }
    false
}

/// Sends the user's answer when `cmd` decides an agent request (permission prompt or plan) and
/// takes the request out of `pending`. Returns every other command unchanged.
fn answer_agent_request(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    cmd: SessionCommand,
    pending: &mut HashMap<String, Value>,
    event_tx: &Sender<AgentEvent>,
) -> Option<SessionCommand> {
    let (request_id, result, what) = match cmd {
        SessionCommand::RespondPermission {
            request_id,
            option_id,
        } => {
            let result = if option_id.is_empty() {
                json!({ "outcome": { "outcome": "cancelled" } })
            } else {
                json!({ "outcome": { "outcome": "selected", "optionId": option_id } })
            };
            (request_id, result, "permission decision")
        }
        SessionCommand::RespondPlan {
            request_id,
            accepted,
            reason,
        } => (
            request_id,
            cursor_create_plan_result(accepted, reason),
            "plan decision",
        ),
        other => return Some(other),
    };
    if let Some(raw_id) = pending.remove(&request_id)
        && let Err(err) = rpc.respond_ok(&raw_id, &result)
    {
        let _ = event_tx.send_blocking(AgentEvent::Error {
            local_id,
            message: format!("Failed to send {what}: {err}"),
        });
    }
    None
}

/// Sends `_session/steering` without waiting; returns its request ID, or `None` when the agent
/// cannot take the message.
fn send_acp_steer(
    session: &AcpSession,
    rpc: &JsonRpcProcess,
    prompt: &str,
    attachments: &[ContextAttachment],
) -> Option<u64> {
    if !session.supports_steering {
        return None;
    }
    let content = acp_prompt_content(prompt, attachments, session.supports_images).ok()?;
    let params = steering_params(&session.remote_id, &content);
    rpc.send_ordered(STEERING_METHOD, &params).ok()
}

fn report_requeued_steer(local_id: LocalSessionId, prompt_id: u64, event_tx: &Sender<AgentEvent>) {
    let _ = event_tx.send_blocking(AgentEvent::SteerFinished {
        local_id,
        prompt_id,
        outcome: SteerOutcome::Requeue,
    });
}

fn acp_prompt_content(
    prompt: &str,
    attachments: &[ContextAttachment],
    supports_images: bool,
) -> Result<Vec<Value>, AgentError> {
    let text = format_prompt_with_attachments(prompt, attachments);
    let mut content = Vec::new();
    if !text.is_empty() {
        content.push(json!({ "type": "text", "text": text }));
    }
    for image in attachments
        .iter()
        .filter_map(|attachment| attachment.image.as_ref())
    {
        if !supports_images {
            return Err(AgentError::Protocol(
                "This agent does not accept image attachments.".into(),
            ));
        }
        content.push(
            json!({ "type": "image", "mimeType": image.mime_type, "data": image.data.as_ref() }),
        );
    }
    Ok(content)
}

/// Emits usage and `TurnCompleted` for a `session/prompt` response.
///
/// Runs on the event loop, so every `session/update` the agent sent before responding has
/// already been forwarded and no late delta can mark the finished turn busy again.
fn finish_acp_prompt_turn(
    local_id: LocalSessionId,
    outcome: Result<Value, AgentError>,
    usage: &Mutex<UsageSnapshot>,
    event_tx: &Sender<AgentEvent>,
) {
    let result = match outcome {
        Ok(result) => result,
        Err(err) => {
            report_acp_turn_error(local_id, &err, event_tx);
            return;
        }
    };
    if let Some(usage_val) = extract_usage_payload(&result)
        && let Ok(mut guard) = usage.lock()
        && apply_acp_usage(usage_val, &mut guard, true)
    {
        let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
            local_id,
            usage: guard.clone(),
        });
    }
    let stop_reason = result
        .get("stopReason")
        .or_else(|| result.get("stop_reason"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let _ = event_tx.send_blocking(AgentEvent::TurnCompleted {
        local_id,
        stop_reason,
    });
}

fn report_acp_turn_error(
    local_id: LocalSessionId,
    err: &impl std::fmt::Display,
    event_tx: &Sender<AgentEvent>,
) {
    let _ = event_tx.send_blocking(AgentEvent::Error {
        local_id,
        message: err.to_string(),
    });
    let _ = event_tx.send_blocking(AgentEvent::TurnCompleted {
        local_id,
        stop_reason: Some(String::from("error")),
    });
}

fn handle_acp_notification(
    local_id: LocalSessionId,
    remote_session_id: &str,
    method: &str,
    params: &Value,
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    match method {
        "_x.ai/session_notification" => {
            for tool_call in state.subagents.extension_notification(params) {
                let _ = event_tx.send_blocking(AgentEvent::ToolCallUpdated {
                    local_id,
                    tool_call,
                });
            }
        }
        TASK_BACKGROUNDED_METHOD | TASK_COMPLETED_METHOD => {
            if let Some(task) = state.grok_tasks.observe(method, params) {
                let _ =
                    event_tx.send_blocking(AgentEvent::BackgroundTaskUpdated { local_id, task });
            }
        }
        "cursor/update_todos" => {
            let _ = event_tx.send_blocking(cursor_todos_event(local_id, params));
        }
        "session/update" => {
            let update = params.get("update").unwrap_or(params);
            state.announced_tools.observe(update);
            if let Some(event) = state.async_tasks.apply(update) {
                forward_async_task_event(local_id, event, state, event_tx);
                return;
            }
            let parent = match state.subagents.route(params, remote_session_id) {
                Route::Main => None,
                Route::Child(launch) => Some(launch),
                Route::Drop => return,
                Route::Launches(launches) => {
                    for tool_call in launches {
                        let _ = event_tx.send_blocking(AgentEvent::ToolCallUpdated {
                            local_id,
                            tool_call,
                        });
                    }
                    return;
                }
            };
            if parent.is_none() {
                observe_current_mode(update, state);
            }
            if let Some(mut event) = map_session_update(local_id, remote_session_id, params) {
                match &mut event {
                    AgentEvent::ToolCallUpdated { tool_call, .. } => {
                        state.subagents.annotate(update, tool_call);
                        tool_call.parent_call_id.clone_from(&parent);
                    }
                    // A subagent's text and thinking stay inside its block.
                    _ if parent.is_some() => return,
                    AgentEvent::ConfigOptionsUpdated { options, .. } => {
                        if let Some(sync) = state.claude_mode.as_mut() {
                            sync.observe(options);
                        }
                        if let Some(chat) = &state.server {
                            chat.restrict_update(options);
                        }
                    }
                    _ => {}
                }
                let (wakeup, task_outputs) = match &mut event {
                    AgentEvent::ToolCallUpdated { tool_call, .. } => (
                        state.wakeups.observe(update, tool_call, SystemTime::now()),
                        state.async_tasks.observe_tool_result(update, tool_call),
                    ),
                    _ => (None, Vec::new()),
                };
                let _ = event_tx.send_blocking(event);
                if let Some(change) = wakeup {
                    let _ = event_tx.send_blocking(AgentEvent::WakeupChanged { local_id, change });
                }
                for task_event in task_outputs {
                    forward_async_task_event(local_id, task_event, state, event_tx);
                }
            }
            for task in state.shell_tasks.observe(update) {
                let _ =
                    event_tx.send_blocking(AgentEvent::BackgroundTaskUpdated { local_id, task });
            }
            if let Some(usage_val) = session_usage_update(params)
                && let Ok(mut guard) = state.usage.lock()
                && apply_acp_usage(usage_val, &mut guard, false)
            {
                let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
                    local_id,
                    usage: guard.clone(),
                });
            }
        }
        _ => debug!(method, "Ignoring unrecognized ACP notification"),
    }
}

/// The event that shows the user an agent request waiting for an answer under `req_key`.
fn agent_request_event(
    local_id: LocalSessionId,
    req_key: String,
    method: &str,
    params: &Value,
) -> Option<AgentEvent> {
    match method {
        "session/request_permission" => Some(AgentEvent::PermissionRequested {
            local_id,
            request: map_permission_request(req_key, params),
        }),
        "cursor/create_plan" => Some(AgentEvent::PlanRequested {
            local_id,
            plan: parse_cursor_create_plan(req_key, params),
        }),
        _ => None,
    }
}

fn handle_acp_server_request(
    local_id: LocalSessionId,
    raw_id: Value,
    method: &str,
    params: &Value,
    rpc: &JsonRpcProcess,
    pending_permissions: &mut HashMap<String, Value>,
    event_tx: &Sender<AgentEvent>,
) {
    match method {
        "session/request_permission" | "cursor/create_plan" => {
            let req_key = raw_id.to_string();
            pending_permissions.insert(req_key.clone(), raw_id);
            if let Some(event) = agent_request_event(local_id, req_key, method, params) {
                let _ = event_tx.send_blocking(event);
            }
        }
        "cursor/update_todos" => {
            let _ = event_tx.send_blocking(cursor_todos_event(local_id, params));
            let todos = parse_plan_todos(params.get("todos"));
            let _ = rpc.respond_ok(
                &raw_id,
                &json!({
                    "outcome": {
                        "outcome": "accepted",
                        "todos": todos_to_json(&todos),
                    }
                }),
            );
        }
        "cursor/ask_question" => {
            // Not yet rendered in the UI — skip so the agent does not hang forever.
            let _ = rpc.respond_ok(
                &raw_id,
                &json!({ "outcome": { "outcome": "skipped", "reason": "CresoEdit does not render ask_question yet" } }),
            );
        }
        "cursor/task" | "cursor/generate_image" => {
            let _ = rpc.respond_ok(&raw_id, &json!({ "outcome": { "outcome": "cancelled" } }));
        }
        _ => {
            let _ = rpc.respond_error(
                &raw_id,
                -32601,
                &format!("Method '{method}' is not implemented by CresoEdit ACP client"),
            );
        }
    }
}

#[cfg(test)]
mod tests;
