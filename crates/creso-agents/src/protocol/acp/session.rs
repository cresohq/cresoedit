mod setup;

pub(crate) use setup::list_acp_sessions_once;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use tracing::debug;

use super::mapping::{
    apply_acp_usage, cursor_create_plan_result, cursor_todos_event, extract_usage_payload,
    map_permission_request, map_session_update, parse_acp_config_options, parse_cursor_create_plan,
    parse_plan_todos, session_usage_update, todos_to_json,
};
use super::transport::spawn;
use crate::hub::{SessionCommand, SessionLaunchSpec, format_prompt_with_attachments};
use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::protocol::transport::{SessionInput, multiplex_session_input};
use crate::{AgentError, AgentEvent, ContextAttachment, LocalSessionId, UsageSnapshot};

use setup::{emit_acp_session_list, initialize_acp_session};

const RPC_PROMPT_TIMEOUT: Duration = Duration::from_secs(3600);

struct AcpSession {
    remote_id: String,
    supports_images: bool,
}

#[derive(Default)]
struct AcpEventLoopState {
    pending_permissions: HashMap<String, Value>,
    usage: Arc<Mutex<UsageSnapshot>>,
}

/// Runs a complete ACP session lifecycle on a dedicated background thread.
pub(crate) fn run_acp_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    cmd_rx: &Receiver<SessionCommand>,
    event_tx: &Sender<AgentEvent>,
) {
    let provider = spec.provider;
    let (rpc, incoming_rx) = match spawn(provider, &spec.binary, &spec.cwd, spec.profile.as_ref()) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!(
                    "Failed to launch {} via ACP: {err}",
                    provider.display_name()
                ),
            });
            let _ = event_tx.send_blocking(AgentEvent::Exited {
                local_id,
                exit_code: None,
            });
            return;
        }
    };

    let Some(session) = initialize_acp_session(local_id, spec, &rpc, &incoming_rx, event_tx) else {
        rpc.shutdown();
        let _ = event_tx.send_blocking(AgentEvent::Exited {
            local_id,
            exit_code: None,
        });
        return;
    };

    let mux_rx = multiplex_session_input("acp", local_id, cmd_rx, incoming_rx);
    run_acp_event_loop(local_id, spec, &session, &rpc, &mux_rx, event_tx);
}

fn run_acp_event_loop(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    session: &AcpSession,
    rpc: &JsonRpcProcess,
    mux_rx: &Receiver<SessionInput>,
    event_tx: &Sender<AgentEvent>,
) {
    let mut state = AcpEventLoopState::default();
    let mut stderr_tail: Vec<String> = Vec::new();

    while let Ok(item) = mux_rx.recv_blocking() {
        match item {
            SessionInput::Command(cmd) => {
                if handle_acp_command(local_id, spec, session, rpc, cmd, &mut state, event_tx) {
                    break;
                }
            }
            SessionInput::Rpc(IncomingRpc::Notification { method, params }) => {
                handle_acp_notification(
                    local_id,
                    &session.remote_id,
                    &method,
                    &params,
                    &state.usage,
                    event_tx,
                );
            }
            SessionInput::Rpc(IncomingRpc::ServerRequest { id, method, params }) => {
                handle_acp_server_request(
                    local_id,
                    id,
                    &method,
                    &params,
                    rpc,
                    &mut state.pending_permissions,
                    event_tx,
                );
            }
            SessionInput::Rpc(IncomingRpc::StderrLine(line)) => {
                if stderr_tail.len() >= 12 {
                    stderr_tail.remove(0);
                }
                stderr_tail.push(line);
            }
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
    match cmd {
        SessionCommand::SendPrompt {
            prompt,
            attachments,
        } => match acp_prompt_content(&prompt, &attachments, session.supports_images) {
            Ok(content) => spawn_acp_prompt_turn(
                local_id,
                remote_session_id,
                &content,
                rpc,
                Arc::clone(&state.usage),
                event_tx,
            ),
            Err(err) => report_acp_turn_error(local_id, &err, event_tx),
        },
        SessionCommand::SetConfigOption { option_id, value } => {
            apply_acp_config_option(
                local_id,
                remote_session_id,
                rpc,
                &option_id,
                &value,
                event_tx,
            );
        }
        SessionCommand::RespondPermission {
            request_id,
            option_id,
        } => {
            if let Some(raw_id) = state.pending_permissions.remove(&request_id) {
                let result = if option_id.is_empty() {
                    json!({ "outcome": { "outcome": "cancelled" } })
                } else {
                    json!({
                        "outcome": {
                            "outcome": "selected",
                            "optionId": option_id,
                        }
                    })
                };
                if let Err(err) = rpc.respond_ok(&raw_id, &result) {
                    let _ = event_tx.send_blocking(AgentEvent::Error {
                        local_id,
                        message: format!("Failed to send permission decision: {err}"),
                    });
                }
            }
        }
        SessionCommand::RespondPlan {
            request_id,
            accepted,
            reason,
        } => {
            if let Some(raw_id) = state.pending_permissions.remove(&request_id) {
                let result = cursor_create_plan_result(accepted, reason);
                if let Err(err) = rpc.respond_ok(&raw_id, &result) {
                    let _ = event_tx.send_blocking(AgentEvent::Error {
                        local_id,
                        message: format!("Failed to send plan decision: {err}"),
                    });
                }
            }
        }
        SessionCommand::SetApprovalMode(_) | SessionCommand::SetCodexNetworkAccess(_) => {}
        SessionCommand::CancelTurn => {
            let _ = rpc.notify("session/cancel", &json!({ "sessionId": remote_session_id }));
        }
        SessionCommand::Rewind { result, .. } => {
            let _ = result.try_send(Err(AgentError::Protocol(String::from(
                "This agent does not support rewinding",
            ))));
        }
        SessionCommand::RefreshSessions => emit_acp_session_list(spec, rpc, event_tx),
        SessionCommand::RefreshUsage => {
            if let Ok(guard) = state.usage.lock() {
                let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
                    local_id,
                    usage: guard.clone(),
                });
            }
        }
        SessionCommand::Close => {
            rpc.shutdown();
            return true;
        }
    }
    false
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

fn spawn_acp_prompt_turn(
    local_id: LocalSessionId,
    session_id: &str,
    content: &[Value],
    rpc: &JsonRpcProcess,
    usage: Arc<Mutex<UsageSnapshot>>,
    event_tx: &Sender<AgentEvent>,
) {
    let params = json!({
        "sessionId": session_id,
        "prompt": content
    });
    // Write the prompt on the command loop before it can handle a subsequent session/cancel.
    let call = match rpc.begin_call("session/prompt", &params) {
        Ok(call) => call,
        Err(err) => {
            report_acp_turn_error(local_id, &err, event_tx);
            return;
        }
    };
    let turn_tx = event_tx.clone();
    if let Err(err) = thread::Builder::new()
        .name(format!("creso-acp-turn-{local_id}"))
        .spawn(move || match call.wait(RPC_PROMPT_TIMEOUT) {
            Ok(result) => {
                if let Some(usage_val) = extract_usage_payload(&result)
                    && let Ok(mut guard) = usage.lock()
                    && apply_acp_usage(usage_val, &mut guard, true)
                {
                    let _ = turn_tx.send_blocking(AgentEvent::UsageUpdated {
                        local_id,
                        usage: guard.clone(),
                    });
                }
                let stop_reason = result
                    .get("stopReason")
                    .or_else(|| result.get("stop_reason"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let _ = turn_tx.send_blocking(AgentEvent::TurnCompleted {
                    local_id,
                    stop_reason,
                });
            }
            Err(err) => report_acp_turn_error(local_id, &err, &turn_tx),
        })
    {
        let _ = rpc.notify("session/cancel", &json!({ "sessionId": session_id }));
        report_acp_turn_error(local_id, &err, event_tx);
    }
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

fn apply_acp_config_option(
    local_id: LocalSessionId,
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    option_id: &str,
    value: &str,
    event_tx: &Sender<AgentEvent>,
) {
    let primary = rpc.call(
        "session/set_config_option",
        &json!({
            "sessionId": remote_session_id,
            "configId": option_id,
            "value": value,
        }),
        Duration::from_secs(10),
    );
    let res = if option_id == "model" || option_id.contains("model") {
        primary.or_else(|_| {
            rpc.call(
                "session/set_model",
                &json!({
                    "sessionId": remote_session_id,
                    "modelId": value,
                }),
                Duration::from_secs(10),
            )
        })
    } else {
        primary
    };
    match res {
        Ok(val) => {
            let updated = parse_acp_config_options(&val);
            if !updated.is_empty() {
                let _ = event_tx.send_blocking(AgentEvent::ConfigOptionsUpdated {
                    local_id,
                    options: updated,
                });
            }
        }
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!("Failed to update option '{option_id}': {err}"),
            });
        }
    }
}

fn handle_acp_notification(
    local_id: LocalSessionId,
    remote_session_id: &str,
    method: &str,
    params: &Value,
    usage: &Arc<Mutex<UsageSnapshot>>,
    event_tx: &Sender<AgentEvent>,
) {
    match method {
        "cursor/update_todos" => {
            let _ = event_tx.send_blocking(cursor_todos_event(local_id, params));
        }
        "session/update" => {
            if let Some(event) = map_session_update(local_id, remote_session_id, params) {
                let _ = event_tx.send_blocking(event);
            }
            if let Some(usage_val) = session_usage_update(params)
                && let Ok(mut guard) = usage.lock()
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
        "session/request_permission" => {
            let req_key = raw_id.to_string();
            pending_permissions.insert(req_key.clone(), raw_id);
            let request = map_permission_request(req_key, params);
            let _ = event_tx.send_blocking(AgentEvent::PermissionRequested { local_id, request });
        }
        "cursor/create_plan" => {
            let req_key = raw_id.to_string();
            pending_permissions.insert(req_key.clone(), raw_id);
            let plan = parse_cursor_create_plan(req_key, params);
            let _ = event_tx.send_blocking(AgentEvent::PlanRequested { local_id, plan });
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
mod tests {
    use super::*;

    #[test]
    fn sends_text_before_embedded_usage() -> Result<(), Box<dyn std::error::Error>> {
        let params = json!({
            "sessionId": "chat-1",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": "Done." },
                "_meta": { "usage": { "inputTokens": 23, "outputTokens": 2 } }
            }
        });

        let usage = Arc::default();
        let (events, received) = async_channel::unbounded();
        handle_acp_notification(7, "chat-1", "session/update", &params, &usage, &events);
        assert!(matches!(
            received.try_recv()?,
            AgentEvent::TextDelta { local_id: 7, delta } if delta == "Done."
        ));
        assert!(matches!(
            received.try_recv()?,
            AgentEvent::UsageUpdated { local_id: 7, usage } if usage.total_tokens() == 25
        ));
        assert!(received.is_empty());
        Ok(())
    }
}
