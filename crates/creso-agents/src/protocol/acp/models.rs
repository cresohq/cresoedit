//! Fetching an ACP agent's model list without a chat: `initialize` + `session/new` in a
//! throwaway folder, then the models (or the model option) and the thinking options from the
//! reply.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::mapping::{
    extract_models_from_config_options, parse_acp_config_options, parse_acp_models,
};
use super::transport::{initialize, spawn};
use crate::cli_manager::probe_cursor_models;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AccountProfile, AgentError, ProbedModels, ProviderId};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// Lists the models and thinking options an ACP agent offers. `cwd` should be a scratch folder
/// so the probe session does not show up in a project's history.
///
/// # Errors
///
/// Returns [`AgentError`] when the agent cannot be started or does not answer.
pub(crate) fn probe_acp_models(
    provider: ProviderId,
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<ProbedModels, AgentError> {
    if provider == ProviderId::Cursor {
        let models = probe_cursor_models(binary, profile);
        if !models.is_empty() {
            return Ok(ProbedModels {
                models,
                thought_options: Vec::new(),
            });
        }
    }
    let (rpc, _rx) = spawn(provider, binary, cwd, profile, &[])?;
    let result = probe_with(&rpc, cwd);
    rpc.shutdown();
    result
}

/// Time for an agent to start and open a session, longer in tests on a busy computer.
const READINESS_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 6 });

/// Check whether a chat can open here without sending a prompt. In particular Cursor's
/// `models` fast path does not check workspace trust, which is enforced at `session/new`.
pub(crate) fn probe_acp_readiness(
    provider: ProviderId,
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<(), AgentError> {
    let (rpc, _rx) = spawn(provider, binary, cwd, profile, &[])?;
    let result = open_probe(&rpc, cwd, READINESS_TIMEOUT);
    rpc.shutdown();
    result.map(|_| ())
}

fn open_probe(
    rpc: &JsonRpcProcess,
    cwd: &Path,
    timeout: Duration,
) -> Result<serde_json::Value, AgentError> {
    initialize(rpc, &json!({}), timeout)?;
    rpc.call(
        "session/new",
        &json!({ "cwd": crate::remote::protocol_cwd(cwd), "mcpServers": [] }),
        timeout,
    )
    .inspect(|session| {
        if let Some(id) = session
            .get("sessionId")
            .or_else(|| session.get("session_id"))
            .and_then(serde_json::Value::as_str)
        {
            crate::chat_files::ChatFiles::record_session(id);
        }
    })
}

/// Asks a running ACP process for its models and thinking options.
pub(super) fn probe_with(rpc: &JsonRpcProcess, cwd: &Path) -> Result<ProbedModels, AgentError> {
    let session = open_probe(rpc, cwd, PROBE_TIMEOUT)?;
    let options = parse_acp_config_options(&session);
    // Match the chat's selector. Antigravity's availableModels also encodes thinking
    // levels in the IDs, but the pickers already offer thinking separately.
    let mut models = extract_models_from_config_options(&options);
    if models.is_empty() {
        models = parse_acp_models(&session);
    }
    let thought_options = options
        .into_iter()
        .filter(|opt| !opt.is_model_option() && opt.is_thought_option())
        .collect();
    Ok(ProbedModels {
        models,
        thought_options,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::Path;

    use super::probe_with;
    use crate::protocol::jsonrpc::JsonRpcProcess;

    #[test]
    fn picker_uses_chat_model_ids_when_thinking_is_separate()
    -> Result<(), Box<dyn std::error::Error>> {
        let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r new || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","models":{"availableModels":[{"modelId":"hydrogen-medium"}]},"configOptions":[{"id":"model","currentValue":"hydrogen","options":[{"value":"hydrogen","name":"Hydrogen"}]},{"id":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]}}'
IFS= read -r rest"#;
        let dir = tempfile::tempdir()?;
        let (rpc, _incoming) =
            JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
        let result = probe_with(&rpc, dir.path());
        rpc.shutdown();
        let probed = result?;
        assert!(matches!(probed.models.as_slice(), [model]
            if model.id == "hydrogen" && model.display_name == "Hydrogen" && model.is_default));
        assert!(
            matches!(probed.thought_options.as_slice(), [level] if level.id == "thought_level")
        );
        Ok(())
    }

    #[test]
    fn reads_models_from_session_new() -> Result<(), Box<dyn std::error::Error>> {
        // Fake agent: answers `initialize` (id 1) and `session/new` (id 2), then idles.
        let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r new || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","models":{"currentModelId":"sonnet","availableModels":[{"modelId":"sonnet","name":"Sonnet"},{"modelId":"opus","name":"Opus"}]},"configOptions":[{"id":"effort","name":"Effort","category":"thought_level","type":"select","currentValue":"high","options":[{"value":"low","name":"Low"},{"value":"high","name":"High"}]},{"id":"mode","name":"Mode","category":"mode","type":"select","currentValue":"default","options":[{"value":"default","name":"Default"}]}]}}'
IFS= read -r rest"#;
        let dir = tempfile::tempdir()?;
        let (rpc, _incoming) =
            JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
        let models = probe_with(&rpc, dir.path());
        rpc.shutdown();
        let probed = models?;
        let ids: Vec<_> = probed.models.into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["sonnet", "opus"]);
        let thought: Vec<_> = probed
            .thought_options
            .iter()
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(thought, ["effort"]);
        let values: Vec<_> = probed
            .thought_options
            .iter()
            .flat_map(|o| o.choices.iter().map(|c| c.value.as_str()))
            .collect();
        assert_eq!(values, ["low", "high"]);
        Ok(())
    }
}
