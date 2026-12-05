//! Fetching a provider's current model list straight from its CLI, so model pickers never
//! depend on a hard-coded list.

use std::fs;
use std::path::{Path, PathBuf};

use crate::protocol::acp::probe_acp_models;
use crate::protocol::codex::probe_codex_models;
use crate::{AccountProfile, AgentError, ModelInfo, ProviderId};

/// Scratch folder the probe sessions run in (keeps them out of project histories).
fn probe_dir() -> PathBuf {
    std::env::temp_dir().join("cresoedit-model-probe")
}

/// Asks the provider's CLI which models it offers. Blocking (starts a short-lived process):
/// call it off the UI thread.
///
/// # Errors
///
/// Returns [`AgentError`] when the CLI cannot be started or does not answer.
pub fn probe_models(
    provider: ProviderId,
    binary: &Path,
    profile: Option<&AccountProfile>,
) -> Result<Vec<ModelInfo>, AgentError> {
    let cwd = probe_dir();
    fs::create_dir_all(&cwd)?;
    match provider {
        ProviderId::Codex => probe_codex_models(binary, profile, &cwd),
        _ => probe_acp_models(provider, binary, profile, &cwd),
    }
}
