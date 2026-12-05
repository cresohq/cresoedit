//! Fetching Codex's model list without a chat (`initialize` + `model/list`).

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::mapping::parse_codex_models;
use super::transport::{initialize_codex_rpc, spawn};
use crate::{AccountProfile, AgentError, ModelInfo};

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Lists the models Codex offers for the account in `profile`.
///
/// # Errors
///
/// Returns [`AgentError`] when `codex app-server` cannot be started or does not answer.
pub(crate) fn probe_codex_models(
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<Vec<ModelInfo>, AgentError> {
    let (rpc, _rx) = spawn(binary, cwd, profile, &[])?;
    if let Err(err) = initialize_codex_rpc(&rpc, PROBE_TIMEOUT) {
        rpc.shutdown();
        return Err(err);
    }
    let list = rpc.call("model/list", &json!({}), PROBE_TIMEOUT);
    rpc.shutdown();
    Ok(parse_codex_models(&list?))
}
