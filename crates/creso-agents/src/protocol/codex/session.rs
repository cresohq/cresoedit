mod commands;
mod policy;
mod rewind;
mod steering;
mod terminals;
mod title;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use tracing::warn;

use super::background::{BackgroundTerminals, output_dir_for};
use super::mapping::{
    ELICITATION_METHOD, apply_codex_token_usage, approval_response, map_elicitation_request,
    map_notification, map_permission_request, name_field, parse_codex_account, parse_codex_models,
    thread_name,
};
use super::models::{build_codex_config_options, initial_codex_model};
use super::rate_limits::CodexUsage;
use super::subagents::CodexSubagents;
use super::transport::{initialize_codex_client, initialize_codex_rpc, spawn, spawn_chat};
use crate::custom_server::codex_server_error;
use crate::hub::{SessionAccess, SessionCommand, SessionLaunchSpec};
use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::protocol::owner::{ProcessOwner, launch_owned};
use crate::protocol::transport::{SessionInput, multiplex_session_input};
use crate::server_chat::ServerChat;
use crate::{AccountProfile, AgentError, AgentEvent, LocalSessionId, ModelInfo, UsageSnapshot};
use policy::{
    codex_approval_policy, codex_config_read_params, codex_sandbox_policy,
    codex_thread_start_params,
};

const CODEX_INIT_TIMEOUT: Duration = Duration::from_secs(20);
const REWIND_INSTRUCTIONS: &str = "Prefer apply_patch for direct changes to workspace files, including simple appends. CresoEdit uses the resulting file edit records to restore files when rewinding a message. Use shell commands when the task calls for them, such as running a formatter or generator.";

struct CodexSessionState {
    thread_id: String,
    models: Vec<ModelInfo>,
    selected_model: String,
    selected_effort: String,
    network_access: bool,
    access: SessionAccess,
    cwd: PathBuf,
    usage: CodexUsage,
    pending_approvals: HashMap<String, PendingApproval>,
    active_turn_id: Option<String>,
    turn_edits: rewind::TurnEdits,
    title_requested: bool,
    stderr_tail: Vec<String>,
    commands: commands::CodexCommands,
    terminals: BackgroundTerminals,
    subagents: CodexSubagents,
    /// Owns the helper process that names the chat, so closing the chat stops it.
    processes: ProcessOwner,
    /// The model server the chat runs on: there is no `OpenAI` account or rate limits to read.
    server: Option<ServerChat>,
}

/// Runs a complete Codex App-Server session lifecycle on a dedicated background thread.
pub(crate) fn run_codex_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    owner: &ProcessOwner,
    cmd_rx: &Receiver<SessionCommand>,
    event_tx: &Sender<AgentEvent>,
) {
    let Some((rpc, incoming_rx, mut state)) = start_codex_session(local_id, spec, owner, event_tx)
    else {
        return;
    };

    let mux_rx = multiplex_session_input("codex", local_id, cmd_rx, incoming_rx);

    while let Ok(item) = mux_rx.recv() {
        match item {
            SessionInput::Command(cmd) => {
                if handle_codex_command(local_id, spec, &rpc, cmd, &mut state, event_tx) {
                    break;
                }
            }
            SessionInput::Rpc(IncomingRpc::Notification { method, params }) => {
                if state.server.is_some() && method.starts_with("account/") {
                    continue;
                }
                if apply_session_notification(
                    local_id, spec, &rpc, &method, &params, &mut state, event_tx,
                ) {
                    continue;
                }
                let (thread_id, open) = (&state.thread_id, &mut state.terminals);
                terminals::observe(local_id, &rpc, thread_id, &method, &params, open, event_tx);
                if let Some(turn_id) = state.active_turn_id.as_deref()
                    && let Some(checkpoint) = state.turn_edits.observe(
                        &method,
                        &params,
                        &state.thread_id,
                        turn_id,
                        &state.cwd,
                    )
                {
                    let _ = event_tx.send_blocking(AgentEvent::CodexCheckpointRecorded {
                        local_id,
                        checkpoint,
                    });
                }
                let server = state.server.as_ref().and_then(ServerChat::custom_server);
                if let Some(chat) = server
                    && let Some(message) = codex_server_error(&chat.name, &method, &params)
                {
                    let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
                    continue;
                }
                handle_codex_notification(
                    local_id,
                    &rpc,
                    &method,
                    &params,
                    &mut state.usage,
                    &mut state.active_turn_id,
                    event_tx,
                );
            }
            SessionInput::Rpc(IncomingRpc::ServerRequest { id, method, params }) => {
                handle_codex_server_request(
                    local_id,
                    id,
                    &method,
                    &params,
                    &rpc,
                    &mut state.pending_approvals,
                    event_tx,
                );
            }
            SessionInput::Rpc(IncomingRpc::StderrLine(line)) => {
                if state.stderr_tail.len() >= 12 {
                    state.stderr_tail.remove(0);
                }
                state.stderr_tail.push(line);
            }
            // Codex never sends ordered requests; its turns end with `turn/completed`.
            SessionInput::Rpc(IncomingRpc::Response { .. }) => {}
            // The hub killed the agent of a closed chat: nothing to report.
            SessionInput::Rpc(IncomingRpc::Exited(_)) if rpc.was_aborted() => break,
            SessionInput::Rpc(IncomingRpc::Exited(code)) => {
                if code.is_some_and(|c| c != 0) && !state.stderr_tail.is_empty() {
                    let _ = event_tx.send_blocking(AgentEvent::Error {
                        local_id,
                        message: state.stderr_tail.join("\n"),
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

/// Starts `codex app-server` (on the model server of such a profile) and opens the session. Reports
/// failures in the chat and returns `None` then.
fn start_codex_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    owner: &ProcessOwner,
    event_tx: &Sender<AgentEvent>,
) -> Option<(JsonRpcProcess, Receiver<IncomingRpc>, CodexSessionState)> {
    let server = crate::server_chat::prepare_or_report(local_id, spec, event_tx).ok()?;
    let launch = || {
        let profile = spec.profile.as_ref();
        spawn_chat(
            &spec.binary,
            &spec.cwd,
            profile,
            &spec.extra_env,
            server.as_ref(),
        )
    };
    let (rpc, incoming_rx) = launch_owned(owner, local_id, event_tx, "codex app-server", launch)?;
    let Some(mut state) = initialize_codex_session(local_id, spec, &rpc, server.as_ref(), event_tx)
    else {
        rpc.shutdown();
        if !rpc.was_aborted() {
            let _ = event_tx.send_blocking(AgentEvent::Exited {
                local_id,
                exit_code: None,
            });
        }
        return None;
    };
    state.processes = owner.clone();
    Some((rpc, incoming_rx, state))
}

/// Handles subagent and thread-level notifications that do not belong to a turn; returns
/// whether it did.
fn apply_session_notification(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    method: &str,
    params: &Value,
    state: &mut CodexSessionState,
    event_tx: &Sender<AgentEvent>,
) -> bool {
    if state
        .subagents
        .forward(local_id, method, params, &state.thread_id, event_tx)
    {
        return true;
    }
    match method {
        "thread/name/updated" => {
            if params.get("threadId").and_then(Value::as_str) == Some(&state.thread_id)
                && let Some(name) = name_field(params, "threadName")
            {
                state.title_requested = true;
                title::emit(local_id, &state.thread_id, name, event_tx);
            }
        }
        "skills/changed" if !spec.oneshot_text => {
            state
                .commands
                .refresh(local_id, rpc, &spec.cwd, true, event_tx);
        }
        _ => return false,
    }
    true
}

/// Reports why the session could not open, unless the chat was closed meanwhile.
fn report_setup_error<T>(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    message: String,
    event_tx: &Sender<AgentEvent>,
) -> Option<T> {
    if !rpc.was_aborted() {
        let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
    }
    None
}

fn initialize_codex_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    server: Option<&ServerChat>,
    event_tx: &Sender<AgentEvent>,
) -> Option<CodexSessionState> {
    // The experimental API lists and stops background terminals.
    if let Err(err) = initialize_codex_client(rpc, CODEX_INIT_TIMEOUT, true) {
        let message = format!("Codex initialize failed: {err}");
        return report_setup_error(local_id, rpc, message, event_tx);
    }

    let mut usage = CodexUsage::default();
    // A chat on a model server has no OpenAI account, and its models come from the server.
    let (account_label, models, selected_model) = server.map_or_else(
        || {
            let label = refresh_codex_account(local_id, rpc, &mut usage, None, event_tx);
            let models = rpc
                .call("model/list", &json!({}), Duration::from_secs(8))
                .ok()
                .map_or_default(|v| parse_codex_models(&v));
            let selected = initial_codex_model(spec, &models);
            (label, models, selected)
        },
        |chat| {
            let label = Some(chat.account_label());
            (label, chat.agent_models(), chat.model.clone())
        },
    );
    let selected_effort = resolve_codex_initial_effort(spec);
    let config_options = build_codex_config_options(&models, &selected_model, &selected_effort);

    let (thread_res, resumed_id) = open_or_resume_codex_thread(spec, rpc, server);
    let resume_failed = codex_resume_id(spec)
        .filter(|_| resumed_id.is_none())
        .map(ToOwned::to_owned);

    let thread_val = match thread_res {
        Ok(val) => val,
        Err(err) => {
            let message = format!("Failed to open Codex thread: {err}");
            return report_setup_error(local_id, rpc, message, event_tx);
        }
    };

    let access = match policy::confirmed_access(spec.access, spec.oneshot_text, &thread_val) {
        Ok(access) => access,
        Err(message) => return report_setup_error(local_id, rpc, message, event_tx),
    };

    let thread_id = thread_val
        .get("thread")
        .and_then(|t| t.get("id"))
        .or_else(|| thread_val.get("threadId"))
        .or_else(|| thread_val.get("id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or(resumed_id)
        .unwrap_or_else(|| String::from("default-thread"));

    if rpc.was_aborted() {
        return None;
    }
    let _ = event_tx.send_blocking(AgentEvent::Connected {
        local_id,
        remote_session_id: thread_id.clone(),
        models: models.clone(),
        config_options,
        account_label,
        supports_images: true,
        supports_steering: true,
        resume_failed,
    });
    let name = thread_val.get("thread").and_then(thread_name);
    if let Some(name) = name {
        title::emit(local_id, &thread_id, name, event_tx);
    }
    let mut state = CodexSessionState {
        thread_id,
        models,
        selected_model,
        selected_effort,
        network_access: spec.codex_network_access,
        access,
        cwd: spec.cwd.clone(),
        usage,
        pending_approvals: HashMap::new(),
        active_turn_id: None,
        turn_edits: rewind::TurnEdits::default(),
        // A hidden read-only subagent already has a title in the parent's card.
        title_requested: name.is_some() || spec.access == SessionAccess::ReadOnly,
        stderr_tail: Vec::new(),
        commands: commands::CodexCommands::default(),
        terminals: BackgroundTerminals::new(output_dir_for(local_id)),
        subagents: CodexSubagents::default(),
        processes: ProcessOwner::default(),
        server: server.cloned(),
    };
    if !spec.oneshot_text {
        state
            .commands
            .refresh(local_id, rpc, &spec.cwd, false, event_tx);
    }
    Some(state)
}

/// Stored thread this session should continue, if any.
fn codex_resume_id(spec: &SessionLaunchSpec) -> Option<&str> {
    spec.resume_remote_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty() && *id != "default-thread")
}

fn open_or_resume_codex_thread(
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    server: Option<&ServerChat>,
) -> (Result<Value, AgentError>, Option<String>) {
    let mut start_params =
        codex_thread_start_params(&spec.cwd, spec.oneshot_text, spec.access, &spec.mcp_servers);
    if let (Some(chat), Some(params)) = (server, start_params.as_object_mut()) {
        params.insert(String::from("model"), json!(chat.model));
    }
    if !spec.oneshot_text
        && let Some(params) = start_params.as_object_mut()
    {
        let effective = rpc.call(
            "config/read",
            &codex_config_read_params(&spec.cwd),
            Duration::from_secs(3),
        );
        if spec.access == SessionAccess::ReadOnly {
            let effective = match effective {
                Ok(result) => result,
                Err(error) => return (Err(error), None),
            };
            params.insert(String::from("config"), policy::read_only_config(&effective));
        } else if let Ok(effective) = effective
            && let Some(config) = effective.get("config").and_then(Value::as_object)
        {
            let instructions = config
                .get("developer_instructions")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map_or_else(
                    || REWIND_INSTRUCTIONS.to_owned(),
                    |configured| format!("{configured}\n\n{REWIND_INSTRUCTIONS}"),
                );
            let instructions = match spec.system_instructions.as_deref() {
                Some(extra) if !extra.trim().is_empty() => format!("{instructions}\n\n{extra}"),
                _ => instructions,
            };
            params.insert(String::from("developerInstructions"), json!(instructions));
        }
    }
    codex_resume_id(spec).map_or_else(
        || {
            let res = rpc.call("thread/start", &start_params, CODEX_INIT_TIMEOUT);
            (res, None)
        },
        |existing_id| {
            let mut resume_params = start_params.clone();
            if let Some(obj) = resume_params.as_object_mut() {
                obj.insert(
                    String::from("threadId"),
                    Value::String(existing_id.to_owned()),
                );
            }
            match rpc.call("thread/resume", &resume_params, CODEX_INIT_TIMEOUT) {
                Ok(val) => (Ok(val), Some(existing_id.to_owned())),
                Err(err) => {
                    warn!(
                        thread_id = existing_id,
                        error = %err,
                        "Codex thread/resume failed; falling back to thread/start"
                    );
                    let fresh = rpc.call("thread/start", &start_params, CODEX_INIT_TIMEOUT);
                    (fresh, None)
                }
            }
        },
    )
}

fn refresh_codex_account(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    usage: &mut CodexUsage,
    quota_notification: Option<&Value>,
    event_tx: &Sender<AgentEvent>,
) -> Option<String> {
    let account = rpc
        .call("account/read", &json!({}), Duration::from_secs(6))
        .ok()?;
    let account_label = parse_codex_account(&account, &mut usage.snapshot);
    if let Some(update) = quota_notification {
        // A notification names one bucket: merge it so other buckets keep their windows. It
        // has no reset credits; resending the last read's would undo a newer read elsewhere.
        usage.rate_limits.apply_update(update);
        usage.snapshot.reset_credits = None;
    } else {
        // Reset credits mark a fresh read: a failed one must not pass on the last read's.
        let limits = rpc.call(
            "account/rateLimits/read",
            &json!({}),
            Duration::from_secs(6),
        );
        if let Ok(limits) = &limits {
            usage.rate_limits.replace_all(limits);
        }
        usage.snapshot.reset_credits = limits
            .ok()
            .and_then(|limits| crate::ResetCredits::parse(&limits));
    }
    usage.snapshot.quota_windows = usage.rate_limits.windows();
    let _ = event_tx.send_blocking(AgentEvent::AccountUpdated {
        local_id,
        account_label: account_label.clone(),
        usage: usage.snapshot.clone(),
    });
    account_label
}

pub(crate) fn probe_codex_account_once(
    binary: &Path,
    profile: &AccountProfile,
    cwd: &Path,
) -> Result<Option<String>, AgentError> {
    let account = read_account(binary, Some(profile), cwd)?;
    Ok(parse_codex_account(&account, &mut UsageSnapshot::default()))
}

/// CLI API-key accounts may have no email or plan label. Check the actual account
/// instead of using the human-readable label as a proxy for authentication.
pub(crate) fn probe_codex_sign_in(
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<bool, AgentError> {
    let reply = read_account(binary, profile, cwd)?;
    Ok(reply.get("account").is_some_and(Value::is_object)
        || reply.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(false))
}

fn read_account(
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<Value, AgentError> {
    let (rpc, _rx) = spawn(binary, cwd, profile, &[])?;
    let account = initialize_codex_rpc(&rpc, Duration::from_secs(6))
        .and_then(|()| rpc.call("account/read", &json!({}), Duration::from_secs(6)));
    rpc.shutdown();
    account
}

fn handle_codex_command(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    cmd: SessionCommand,
    state: &mut CodexSessionState,
    event_tx: &Sender<AgentEvent>,
) -> bool {
    match cmd {
        SessionCommand::SendPrompt {
            prompt,
            attachments,
        } => {
            commands::send_prompt(local_id, spec, rpc, state, &prompt, &attachments, event_tx);
        }
        SessionCommand::SteerPrompt {
            prompt_id,
            prompt,
            attachments,
        } => {
            steering::steer(
                local_id,
                rpc,
                state,
                prompt_id,
                &prompt,
                &attachments,
                event_tx,
            );
        }
        SessionCommand::SetConfigOption { option_id, value } => {
            match option_id.as_str() {
                "model" => state.selected_model = value,
                "reasoning_effort" => state.selected_effort = value,
                _ => {}
            }
            let updated = build_codex_config_options(
                &state.models,
                &state.selected_model,
                &state.selected_effort,
            );
            let _ = event_tx.send_blocking(AgentEvent::ConfigOptionsUpdated {
                local_id,
                options: updated,
            });
        }
        SessionCommand::RespondPermission {
            request_id,
            option_id,
        } => {
            if let Some(pending) = state.pending_approvals.remove(&request_id) {
                let response = approval_response(pending.elicitation, &option_id);
                if let Err(err) = rpc.respond_ok(&pending.raw_id, &response) {
                    let _ = event_tx.send_blocking(AgentEvent::Error {
                        local_id,
                        message: format!("Failed to respond to Codex approval: {err}"),
                    });
                }
            }
        }
        SessionCommand::RespondPlan { .. } | SessionCommand::SetApprovalMode(_) => {}
        SessionCommand::StopBackgroundTask { task_id } => {
            let (thread_id, open) = (&state.thread_id, &mut state.terminals);
            terminals::stop(local_id, rpc, thread_id, &task_id, open, event_tx);
        }
        SessionCommand::SetCodexNetworkAccess(enabled) => {
            state.network_access = enabled;
        }
        SessionCommand::CancelTurn => {
            let mut params = json!({ "threadId": state.thread_id });
            if let (Some(obj), Some(turn_id)) = (params.as_object_mut(), &state.active_turn_id) {
                obj.insert(String::from("turnId"), Value::String(turn_id.clone()));
            }
            let _ = rpc.call("turn/interrupt", &params, Duration::from_secs(5));
        }
        SessionCommand::Rewind { plan, result } => {
            let _ = result.try_send(rewind::rewind(rpc, state, plan));
        }
        SessionCommand::RefreshUsage if state.server.is_some() => {
            let usage = state.usage.snapshot.clone();
            let _ = event_tx.send_blocking(AgentEvent::UsageUpdated { local_id, usage });
        }
        SessionCommand::RefreshUsage => {
            refresh_codex_account(local_id, rpc, &mut state.usage, None, event_tx);
        }
        SessionCommand::Close => {
            rpc.shutdown();
            return true;
        }
    }
    false
}

fn handle_codex_notification(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    method: &str,
    params: &Value,
    usage: &mut CodexUsage,
    active_turn_id: &mut Option<String>,
    event_tx: &Sender<AgentEvent>,
) {
    match method {
        "thread/tokenUsage/updated" => {
            apply_codex_token_usage(params, &mut usage.snapshot);
            let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
                local_id,
                usage: usage.snapshot.clone(),
            });
        }
        "account/updated" => {
            refresh_codex_account(local_id, rpc, usage, None, event_tx);
        }
        "account/rateLimits/updated" => {
            refresh_codex_account(local_id, rpc, usage, Some(params), event_tx);
        }
        _ => {
            if method == "turn/completed" {
                *active_turn_id = None;
            }
            if let Some(event) = map_notification(local_id, method, params) {
                let _ = event_tx.send_blocking(event);
            }
        }
    }
}

fn handle_codex_server_request(
    local_id: LocalSessionId,
    raw_id: Value,
    method: &str,
    params: &Value,
    rpc: &JsonRpcProcess,
    pending_approvals: &mut HashMap<String, PendingApproval>,
    event_tx: &Sender<AgentEvent>,
) {
    let elicitation = method == ELICITATION_METHOD;
    if elicitation
        || matches!(
            method,
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
        )
    {
        let req_key = raw_id.to_string();
        let request = if elicitation {
            map_elicitation_request(req_key.clone(), params)
        } else {
            map_permission_request(req_key.clone(), method, params)
        };
        if request.options.is_empty() {
            let _ = rpc.respond_error(&raw_id, -32602, "No supported approval decision");
            return;
        }

        pending_approvals.insert(
            req_key,
            PendingApproval {
                raw_id,
                elicitation,
            },
        );
        let _ = event_tx.send_blocking(AgentEvent::PermissionRequested { local_id, request });
    } else {
        let message = format!("Method '{method}' is not implemented by CresoEdit Codex client");
        let _ = rpc.respond_error(&raw_id, -32601, &message);
        let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
    }
}

/// A Codex server request waiting for the user's decision.
struct PendingApproval {
    raw_id: Value,
    /// MCP elicitation (answered with `action`) instead of an item approval (`decision`).
    elicitation: bool,
}

fn resolve_codex_initial_effort(spec: &SessionLaunchSpec) -> String {
    const ALLOWED: &[&str] = &["low", "medium", "high"];
    if spec.oneshot_text {
        return String::from("low");
    }
    spec.initial_config
        .get("reasoning_effort")
        .or_else(|| spec.initial_config.get("thought_level"))
        .or_else(|| spec.initial_config.get("effort"))
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| ALLOWED.contains(value))
        .map_or_else(|| String::from("medium"), ToOwned::to_owned)
}

#[cfg(test)]
mod tests;
