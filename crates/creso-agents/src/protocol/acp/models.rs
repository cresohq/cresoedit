//! Fetching an ACP agent's model list without a chat: `initialize` + `session/new` in a
//! throwaway folder, then the models (or the model option) from the reply.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::mapping::{
    extract_models_from_config_options, parse_acp_config_options, parse_acp_models,
};
use super::transport::{initialize, spawn};
use crate::cli_manager::probe_cursor_models;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AccountProfile, AgentError, ModelInfo, ProviderId};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// Lists the models an ACP agent offers. `cwd` should be a scratch folder so the probe session
/// does not show up in a project's history.
///
/// # Errors
///
/// Returns [`AgentError`] when the agent cannot be started or does not answer.
pub(crate) fn probe_acp_models(
    provider: ProviderId,
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<Vec<ModelInfo>, AgentError> {
    if provider == ProviderId::Cursor {
        let models = probe_cursor_models(binary, profile);
        if !models.is_empty() {
            return Ok(models);
        }
    }
    let (rpc, _rx) = spawn(provider, binary, cwd, profile, &[])?;
    let result = probe_with(&rpc, cwd);
    rpc.shutdown();
    result
}

/// Asks a running ACP process for its models.
pub(super) fn probe_with(rpc: &JsonRpcProcess, cwd: &Path) -> Result<Vec<ModelInfo>, AgentError> {
    initialize(rpc, &json!({}), PROBE_TIMEOUT)?;
    let session = rpc.call(
        "session/new",
        &json!({ "cwd": cwd.display().to_string(), "mcpServers": [] }),
        PROBE_TIMEOUT,
    )?;
    let models = parse_acp_models(&session);
    if models.is_empty() {
        return Ok(extract_models_from_config_options(
            &parse_acp_config_options(&session),
        ));
    }
    Ok(models)
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::Path;

    use super::probe_with;
    use crate::protocol::jsonrpc::JsonRpcProcess;

    #[test]
    fn reads_models_from_session_new() -> Result<(), Box<dyn std::error::Error>> {
        // Fake agent: answers `initialize` (id 1) and `session/new` (id 2), then idles.
        let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r new || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","models":{"currentModelId":"sonnet","availableModels":[{"modelId":"sonnet","name":"Sonnet"},{"modelId":"opus","name":"Opus"}]}}}'
IFS= read -r rest"#;
        let dir = tempfile::tempdir()?;
        let (rpc, _incoming) =
            JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
        let models = probe_with(&rpc, dir.path());
        rpc.shutdown();
        let ids: Vec<_> = models?.into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["sonnet", "opus"]);
        Ok(())
    }
}
