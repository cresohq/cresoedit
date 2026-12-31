use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use async_channel::Sender;
use serde_json::{Value, json};
use tracing::{debug, warn};

use super::super::background::{
    acp_client_capabilities, acp_session_params, append_system_instructions,
};
use super::super::mapping::{
    acp_title, acp_title_event, extract_models_from_config_options, parse_acp_config_options,
    parse_acp_models,
};
use super::super::steering::supports_steering;
use super::super::transport::initialize;
use super::AcpSession;
use super::claude_mode::start_claude_mode;
use super::load::{LoadContext, LoadEnd, LoadReplay, load_exit_message, wait_for_load};
use crate::cli_manager::probe_cursor_models;
use crate::creso_mcp::delegation::system_prompt_channel;
use crate::hub::SessionLaunchSpec;
use crate::oneshot::oneshot_model_choice;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::protocol::transport::SessionInput;
use crate::server_chat::ServerChat;
use crate::{
    AgentError, AgentEvent, ConfigOption, ConfigOptionChoice, LocalSessionId, ModelInfo, ProviderId,
};

const RPC_INIT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a failed write to the agent waits for the agent's exit to report it.
const EXIT_REPORT_WAIT: Duration = Duration::from_secs(2);

/// Why no session was opened.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SetupFailure {
    /// The chat was closed while it connected; nothing to report.
    Closed,
    /// Opening failed and the error was reported; the agent exited with this code, if known.
    Failed { exit_code: Option<i32> },
}

/// Opens or restores the ACP session.
///
/// Also returns what arrived from the agent and the user while the session opened and that the
/// event loop still has to handle, oldest first.
pub(super) fn initialize_acp_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    (inputs, server): (&Receiver<SessionInput>, Option<&ServerChat>),
    event_tx: &Sender<AgentEvent>,
) -> Result<(AcpSession, LoadReplay), SetupFailure> {
    let failed = SetupFailure::Failed { exit_code: None };
    let init_res = match initialize(
        rpc,
        &acp_client_capabilities(spec.provider, spec.prompt_suggestions && !spec.oneshot_text),
        RPC_INIT_TIMEOUT,
    ) {
        Ok(res) => res,
        Err(_) if rpc.was_aborted() => return Err(SetupFailure::Closed),
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!("ACP initialize failed: {err}"),
            });
            return Err(failed);
        }
    };

    let ctx = LoadContext {
        local_id,
        rpc,
        inputs,
        event_tx,
    };
    let (session_result, loaded_id, mut replay) = open_or_resume_acp_session(spec, &ctx)?;

    let session_val = match session_result {
        Ok(val) => val,
        Err(_) if rpc.was_aborted() => return Err(SetupFailure::Closed),
        Err(err) => {
            let message = session_open_error(spec.provider, &init_res, &err);
            let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
            return Err(failed);
        }
    };

    let loaded = loaded_id.is_some();
    let remote_session_id = session_val
        .get("sessionId")
        .or_else(|| session_val.get("session_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or(loaded_id)
        .inspect(|id| crate::chat_files::ChatFiles::record_session(id))
        .unwrap_or_else(|| String::from("default"));

    let (mut models, mut config_options) = resolve_initial_models_and_options(spec, &session_val);
    if let Some(chat) = server {
        models = chat.agent_models();
        chat.restrict_options(&mut config_options);
    }
    apply_acp_initial_model(&remote_session_id, rpc, &mut config_options, &models, spec);
    apply_acp_initial_config(
        &remote_session_id,
        rpc,
        &mut config_options,
        &spec.initial_config,
    );
    // Both answers above can list the agent's own cloud models again.
    if let Some(chat) = server.filter(|chat| chat.custom_server().is_some()) {
        chat.restrict_options(&mut config_options);
    }
    let (claude_mode, mode_error) =
        start_claude_mode(spec, &remote_session_id, rpc, &mut config_options);
    let supports_images = init_res
        .pointer("/agentCapabilities/promptCapabilities/image")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let supports_steering = supports_steering(&init_res);
    if rpc.was_aborted() {
        return Err(SetupFailure::Closed);
    }
    let _ = event_tx.send_blocking(AgentEvent::Connected {
        local_id,
        remote_session_id: remote_session_id.clone(),
        models,
        config_options,
        account_label: server
            .map(ServerChat::account_label)
            .or_else(|| spec.profile.as_ref()?.account_hint.clone()),
        supports_images,
        supports_steering,
        resume_failed: failed_acp_resume(spec, loaded),
    });
    if let Some(message) = mode_error {
        let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
    }
    if let Some(title) = replay.title.as_deref().or_else(|| acp_title(&session_val)) {
        let _ = event_tx.send_blocking(acp_title_event(local_id, &remote_session_id, title));
    }
    report_replay(local_id, &mut replay, event_tx);

    let session = AcpSession {
        remote_id: remote_session_id,
        supports_images,
        supports_steering,
        claude_mode,
        first_message_context: first_message_context(spec, loaded),
    };
    Ok((session, replay))
}

/// Reports the agent's commands and open requests that arrived while the session opened.
fn report_replay(local_id: LocalSessionId, replay: &mut LoadReplay, event_tx: &Sender<AgentEvent>) {
    if let Some(commands) = replay.commands.take() {
        let _ = event_tx.send_blocking(AgentEvent::CommandsUpdated {
            local_id,
            commands: commands.into(),
        });
    }
    for event in replay.unanswered_request_events(local_id) {
        let _ = event_tx.send_blocking(event);
    }
}

/// The system instructions the first message has to carry: those of a new session whose agent has
/// no system prompt channel. A loaded session has them in its history.
fn first_message_context(spec: &SessionLaunchSpec, loaded: bool) -> Option<String> {
    if loaded || system_prompt_channel(spec.provider) {
        return None;
    }
    spec.system_instructions.clone()
}

/// Error shown when the agent could not open a session, with a sign-in hint when it needs one.
fn session_open_error(provider: ProviderId, init_res: &Value, err: &AgentError) -> String {
    let mut message = format!("Failed to create ACP session: {err}");
    if crate::is_workspace_trust_error(&message) {
        return crate::workspace_trust::WORKSPACE_TRUST_HINT.to_owned();
    }
    if init_res
        .get("authMethods")
        .and_then(Value::as_array)
        .is_some_and(|methods| !methods.is_empty())
    {
        message.push_str(" (");
        message.push_str(
            provider
                .terminal_login_hint()
                .unwrap_or("Try signing in via Settings → Providers"),
        );
        message.push(')');
    }
    message
}

fn apply_acp_initial_model(
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    config_options: &mut Vec<ConfigOption>,
    models: &[ModelInfo],
    spec: &SessionLaunchSpec,
) {
    let oneshot_model = spec
        .oneshot_text
        .then(|| oneshot_model_choice(spec.provider, spec.initial_model.as_deref(), models))
        .flatten();
    let Some(wanted_model) = oneshot_model.as_deref().or_else(|| {
        spec.initial_model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
    }) else {
        return;
    };
    let Some(opt_idx) = config_options
        .iter()
        .position(ConfigOption::is_model_option)
    else {
        return;
    };
    let Some(model_opt) = config_options.get(opt_idx) else {
        return;
    };
    if model_opt.current_value == wanted_model {
        return;
    }
    // Saved routines can use an ID from availableModels (e.g. Antigravity's model
    // plus thinking level) even when the chat selector lists only base models.
    if !model_opt.choices.is_empty()
        && !model_opt
            .choices
            .iter()
            .any(|choice| choice.value == wanted_model)
        && !models.iter().any(|model| model.id == wanted_model)
    {
        return;
    }
    let option_id = model_opt.id.clone();
    let res = rpc
        .call(
            "session/set_config_option",
            &json!({
                "sessionId": remote_session_id,
                "configId": option_id,
                "value": wanted_model,
            }),
            Duration::from_secs(10),
        )
        .or_else(|_| {
            rpc.call(
                "session/set_model",
                &json!({
                    "sessionId": remote_session_id,
                    "modelId": wanted_model,
                }),
                Duration::from_secs(10),
            )
        });
    match res {
        Ok(val) => {
            let updated = parse_acp_config_options(&val);
            if updated.is_empty() {
                if let Some(opt) = config_options.get_mut(opt_idx) {
                    wanted_model.clone_into(&mut opt.current_value);
                }
            } else {
                *config_options = updated;
            }
        }
        Err(err) => {
            debug!(
                model = wanted_model,
                error = %err,
                "Saved ACP model could not be applied on startup; keeping provider default"
            );
        }
    }
}

fn apply_acp_initial_config(
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    config_options: &mut Vec<ConfigOption>,
    initial_config: &BTreeMap<String, String>,
) {
    for (option_id, wanted) in initial_config {
        let wanted = wanted.trim();
        if option_id.trim().is_empty() || wanted.is_empty() {
            continue;
        }
        let Some(opt_idx) = config_options.iter().position(|opt| opt.id == *option_id) else {
            continue;
        };
        let Some(opt) = config_options.get(opt_idx) else {
            continue;
        };
        if opt.is_model_option() || !opt.is_thought_option() {
            continue;
        }
        if opt.current_value == wanted {
            continue;
        }
        if !opt.choices.is_empty() && !opt.choices.iter().any(|choice| choice.value == wanted) {
            continue;
        }
        let res = rpc.call(
            "session/set_config_option",
            &json!({
                "sessionId": remote_session_id,
                "configId": option_id,
                "value": wanted,
            }),
            Duration::from_secs(10),
        );
        match res {
            Ok(val) => {
                let updated = parse_acp_config_options(&val);
                if updated.is_empty() {
                    if let Some(opt) = config_options.get_mut(opt_idx) {
                        wanted.clone_into(&mut opt.current_value);
                    }
                } else {
                    *config_options = updated;
                }
            }
            Err(err) => {
                debug!(
                    option_id = %option_id,
                    value = wanted,
                    error = %err,
                    "Saved ACP config option could not be applied on startup; keeping provider default"
                );
            }
        }
    }
}

/// Stored session this connection should load, if any.
fn acp_resume_id(spec: &SessionLaunchSpec) -> Option<&str> {
    spec.resume_remote_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty() && *id != "default")
}

/// Stored session the agent could not load, so this connection runs a fresh one.
fn failed_acp_resume(spec: &SessionLaunchSpec, loaded: bool) -> Option<String> {
    acp_resume_id(spec)
        .filter(|_| !loaded)
        .map(ToOwned::to_owned)
}

/// The opened session's result (or why it could not be opened), the stored session ID when it
/// was loaded, and what arrived meanwhile.
type OpenedSession = (Result<Value, AgentError>, Option<String>, LoadReplay);

fn open_or_resume_acp_session(
    spec: &SessionLaunchSpec,
    ctx: &LoadContext<'_>,
) -> Result<OpenedSession, SetupFailure> {
    let cwd = crate::remote::protocol_cwd(&spec.cwd);
    let instructions = spec.system_instructions.as_deref();
    let new_session = || {
        let mut params = acp_session_params(
            spec.provider,
            &cwd,
            None,
            spec.oneshot_text,
            spec.prompt_suggestions,
            &spec.mcp_servers,
        );
        append_system_instructions(&mut params, spec.provider, instructions);
        ctx.rpc.call("session/new", &params, RPC_INIT_TIMEOUT)
    };
    let Some(existing_id) = acp_resume_id(spec) else {
        return Ok((new_session(), None, LoadReplay::default()));
    };
    let mut params = acp_session_params(
        spec.provider,
        &cwd,
        Some(existing_id),
        spec.oneshot_text,
        spec.prompt_suggestions,
        &spec.mcp_servers,
    );
    append_system_instructions(&mut params, spec.provider, instructions);
    let sent = ctx.rpc.send_ordered("session/load", &params);
    let load_id = sent.as_ref().ok().copied();
    // An unwritten load only waits for the exit that explains it.
    let timeout = load_id.map_or(EXIT_REPORT_WAIT, |_| RPC_INIT_TIMEOUT);
    let (end, mut replay) = wait_for_load(ctx, existing_id, load_id, timeout);
    match (end, sent) {
        (LoadEnd::Loaded(val), _) => Ok((Ok(val), Some(existing_id.to_owned()), replay)),
        (LoadEnd::Exited(exit_code), _) => Err(report_load_exit(spec, ctx, exit_code, &replay)),
        (LoadEnd::Closed, _) => Err(SetupFailure::Closed),
        (LoadEnd::Failed(err), sent) => {
            // A load that could not even be written explains the failure better than its timeout.
            let load_err = sent.err().unwrap_or(err);
            warn!(
                session_id = existing_id,
                error = %load_err,
                "ACP session/load failed; falling back to a fresh session/new"
            );
            replay.forget_session_details();
            let fresh = new_session();
            if fresh.is_ok() {
                return Ok((fresh, None, replay));
            }
            // The agent may have refused the load and then quit: report its exit, not the
            // broken pipe the fresh session ran into.
            let (end, later) = wait_for_load(ctx, existing_id, None, EXIT_REPORT_WAIT);
            replay.append(later);
            match end {
                LoadEnd::Exited(exit_code) => Err(report_load_exit(spec, ctx, exit_code, &replay)),
                LoadEnd::Closed => Err(SetupFailure::Closed),
                LoadEnd::Loaded(_) | LoadEnd::Failed(_) => Ok((fresh, None, replay)),
            }
        }
    }
}

/// Reports an agent that exited while the chat was restored.
fn report_load_exit(
    spec: &SessionLaunchSpec,
    ctx: &LoadContext<'_>,
    exit_code: Option<i32>,
    replay: &LoadReplay,
) -> SetupFailure {
    if ctx.rpc.was_aborted() {
        return SetupFailure::Closed;
    }
    let message = load_exit_message(spec.provider, exit_code, &replay.backlog);
    let _ = ctx.event_tx.send_blocking(AgentEvent::Error {
        local_id: ctx.local_id,
        message,
    });
    SetupFailure::Failed { exit_code }
}

fn resolve_initial_models_and_options(
    spec: &SessionLaunchSpec,
    session_val: &Value,
) -> (Vec<ModelInfo>, Vec<ConfigOption>) {
    let mut models = parse_acp_models(session_val);
    let mut config_options = parse_acp_config_options(session_val);
    if models.is_empty() && spec.provider == ProviderId::Cursor {
        models = probe_cursor_models(&spec.binary, spec.profile.as_ref());
    }
    if models.is_empty() {
        models = extract_models_from_config_options(&config_options);
    } else if !config_options
        .iter()
        .any(|opt| opt.category.as_deref() == Some("model") || opt.id == "model")
    {
        let current = models
            .iter()
            .find(|m| m.is_default)
            .or_else(|| models.first())
            .map_or_default(|m| m.id.clone());
        config_options.insert(
            0,
            ConfigOption {
                id: String::from("model"),
                category: Some(String::from("model")),
                label: String::from("Model"),
                current_value: current,
                choices: models
                    .iter()
                    .map(|m| ConfigOptionChoice {
                        value: m.id.clone(),
                        label: m.display_name.clone(),
                    })
                    .collect(),
            },
        );
    }
    (models, config_options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_trust_refusals_do_not_suggest_signing_in() {
        let error =
            AgentError::Protocol(String::from("Workspace Trust Required: /p is not trusted."));
        let init = json!({"authMethods": [{"id":"cursor"}]});
        let message = session_open_error(ProviderId::Cursor, &init, &error);
        assert!(message.contains("Run `agent`"));
        assert!(!message.contains("signing in"));
    }
}
