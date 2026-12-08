use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use tracing::{debug, warn};

use super::super::background::{acp_client_capabilities, acp_session_params};
use super::super::commands::parse_available_commands;
use super::super::mapping::{
    acp_title, acp_title_event, acp_title_update, acp_update_kind,
    extract_models_from_config_options, parse_acp_config_options, parse_acp_models,
    parse_acp_session_list,
};
use super::super::steering::supports_steering;
use super::super::transport::{initialize, spawn};
use super::AcpSession;
use crate::cli_manager::probe_cursor_models;
use crate::hub::SessionLaunchSpec;
use crate::oneshot::oneshot_model_choice;
use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};
use crate::{
    AccountProfile, AgentCommand, AgentError, AgentEvent, ConfigOption, ConfigOptionChoice,
    LocalSessionId, ModelInfo, ProviderId, SessionSummary,
};

const RPC_INIT_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) fn initialize_acp_session(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    incoming_rx: &Receiver<IncomingRpc>,
    event_tx: &Sender<AgentEvent>,
) -> Option<AcpSession> {
    let init_res = match initialize(
        rpc,
        &acp_client_capabilities(spec.provider),
        RPC_INIT_TIMEOUT,
    ) {
        Ok(res) => res,
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: format!("ACP initialize failed: {err}"),
            });
            return None;
        }
    };

    let (session_result, loaded_id) = open_or_resume_acp_session(spec, rpc);

    let session_val = match session_result {
        Ok(val) => val,
        Err(err) => {
            let mut message = format!("Failed to create ACP session: {err}");
            if init_res
                .get("authMethods")
                .and_then(Value::as_array)
                .is_some_and(|methods| !methods.is_empty())
            {
                message.push_str(" (");
                message.push_str(
                    spec.provider
                        .terminal_login_hint()
                        .unwrap_or("Try signing in via Settings → Agents"),
                );
                message.push(')');
            }
            let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
            return None;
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
        .unwrap_or_else(|| String::from("default"));

    let replay = if loaded {
        drain_acp_load_replay(incoming_rx, &remote_session_id)
    } else {
        LoadReplay::default()
    };
    let (models, mut config_options) = resolve_initial_models_and_options(spec, &session_val);
    let oneshot_model = spec
        .oneshot_text
        .then(|| oneshot_model_choice(spec.provider, spec.initial_model.as_deref(), &models))
        .flatten();
    if let Some(initial_model) = oneshot_model.as_deref().or_else(|| {
        spec.initial_model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
    }) {
        apply_acp_initial_model(&remote_session_id, rpc, &mut config_options, initial_model);
    }
    apply_acp_initial_config(
        &remote_session_id,
        rpc,
        &mut config_options,
        &spec.initial_config,
    );
    let supports_images = init_res
        .pointer("/agentCapabilities/promptCapabilities/image")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let supports_steering = supports_steering(&init_res);
    let _ = event_tx.send_blocking(AgentEvent::Connected {
        local_id,
        remote_session_id: remote_session_id.clone(),
        models,
        config_options,
        account_label: spec.profile.as_ref().and_then(|p| p.account_hint.clone()),
        supports_images,
        supports_steering,
        resume_failed: failed_acp_resume(spec, loaded),
    });
    if let Some(title) = replay.title.as_deref().or_else(|| acp_title(&session_val)) {
        let _ = event_tx.send_blocking(acp_title_event(local_id, &remote_session_id, title));
    }
    if let Some(commands) = replay.commands {
        let _ = event_tx.send_blocking(AgentEvent::CommandsUpdated {
            local_id,
            commands: commands.into(),
        });
    }

    Some(AcpSession {
        remote_id: remote_session_id,
        supports_images,
        supports_steering,
    })
}

fn apply_acp_initial_model(
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    config_options: &mut Vec<ConfigOption>,
    wanted_model: &str,
) {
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
    if !model_opt.choices.is_empty()
        && !model_opt
            .choices
            .iter()
            .any(|choice| choice.value == wanted_model)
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

fn open_or_resume_acp_session(
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
) -> (Result<Value, AgentError>, Option<String>) {
    let cwd = spec.cwd.display().to_string();
    acp_resume_id(spec).map_or_else(
        || {
            let res = rpc.call(
                "session/new",
                &acp_session_params(spec.provider, &cwd, None, spec.oneshot_text),
                RPC_INIT_TIMEOUT,
            );
            (res, None)
        },
        |existing_id| match rpc.call(
            "session/load",
            &acp_session_params(spec.provider, &cwd, Some(existing_id), spec.oneshot_text),
            RPC_INIT_TIMEOUT,
        ) {
            Ok(val) => (Ok(val), Some(existing_id.to_owned())),
            Err(load_err) => {
                warn!(
                    session_id = existing_id,
                    error = %load_err,
                    "ACP session/load failed; falling back to a fresh session/new"
                );
                let fresh = rpc.call(
                    "session/new",
                    &acp_session_params(spec.provider, &cwd, None, spec.oneshot_text),
                    RPC_INIT_TIMEOUT,
                );
                (fresh, None)
            }
        },
    )
}

/// Session metadata kept from the frames an agent sends while replaying a loaded session.
#[derive(Debug, Default, PartialEq, Eq)]
struct LoadReplay {
    title: Option<String>,
    commands: Option<Vec<AgentCommand>>,
}

/// Discards replayed messages already persisted by CresoEdit, keeping the provider's title and
/// slash commands.
fn drain_acp_load_replay(
    incoming_rx: &Receiver<IncomingRpc>,
    remote_session_id: &str,
) -> LoadReplay {
    let mut replay = LoadReplay::default();
    while let Ok(msg) = incoming_rx.try_recv() {
        match msg {
            IncomingRpc::Notification { method, params } if method == "session/update" => {
                if let Some(name) = acp_title_update(&params, remote_session_id) {
                    replay.title = Some(name.to_owned());
                }
                let update = params.get("update").unwrap_or(&params);
                if matches!(
                    acp_update_kind(update),
                    "available_commands_update" | "availableCommandsUpdate"
                ) {
                    replay.commands = Some(parse_available_commands(update));
                }
            }
            other => {
                debug!(?other, "Skipped pre-loop ACP frame during session/load");
            }
        }
    }
    replay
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

pub(super) fn emit_acp_session_list(
    spec: &SessionLaunchSpec,
    rpc: &JsonRpcProcess,
    event_tx: &Sender<AgentEvent>,
) {
    let profile_id = spec.profile.as_ref().map(|p| p.id.clone());
    if let Ok(list_val) = rpc.call(
        "session/list",
        &json!({ "cwd": spec.cwd.display().to_string() }),
        Duration::from_secs(6),
    ) {
        let sessions = parse_acp_session_list(&list_val, spec.provider, profile_id.as_deref());
        let _ = event_tx.send_blocking(AgentEvent::SessionsListed {
            provider: spec.provider,
            profile_id,
            sessions,
        });
    }
}

/// Queries ACP `session/list` in a short-lived background process when no live session is open yet.
///
/// # Errors
///
/// Returns [`AgentError`] if launching or initializing ACP fails.
pub(crate) fn list_acp_sessions_once(
    provider: ProviderId,
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<Vec<SessionSummary>, AgentError> {
    let (rpc, _rx) = spawn(provider, binary, cwd, profile, &[])?;
    let init_result = initialize(&rpc, &json!({}), Duration::from_secs(10));
    if let Err(err) = init_result {
        rpc.shutdown();
        return Err(err);
    }
    let list_val = rpc.call(
        "session/list",
        &json!({ "cwd": cwd.display().to_string() }),
        Duration::from_secs(6),
    );
    rpc.shutdown();
    let val = list_val?;
    Ok(parse_acp_session_list(
        &val,
        provider,
        profile.map(|p| p.id.as_str()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_replay_keeps_only_the_session_title_and_commands()
    -> Result<(), Box<dyn std::error::Error>> {
        let params = serde_json::json!({
            "sessionId": "chat-1",
            "update": { "sessionUpdate": "session_info_update", "title": " Fix parser " }
        });
        let (replay, incoming) = async_channel::unbounded();
        replay.try_send(IncomingRpc::Notification {
            method: String::from("session/update"),
            params: serde_json::json!({
                "sessionId": "chat-1",
                "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Replayed message" } }
            }),
        })?;
        replay.try_send(IncomingRpc::Notification {
            method: String::from("session/update"),
            params,
        })?;
        replay.try_send(IncomingRpc::Notification {
            method: String::from("session/update"),
            params: serde_json::json!({
                "sessionId": "chat-1",
                "update": {
                    "sessionUpdate": "available_commands_update",
                    "availableCommands": [{ "name": "compact", "description": "Compact" }]
                }
            }),
        })?;
        let restored = drain_acp_load_replay(&incoming, "chat-1");
        assert_eq!(restored.title.as_deref(), Some("Fix parser"));
        assert_eq!(
            restored.commands.as_deref().map(<[AgentCommand]>::len),
            Some(1)
        );
        assert!(incoming.is_empty());
        Ok(())
    }
}
