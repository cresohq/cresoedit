//! Where agent CLIs are looked for, and the switch that hides the installed ones.

use std::env;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{binary_identity, claude_install, explicit_binary, is_executable_file};
use crate::ProviderId;

/// Environment variable (`1`) that hides the agent CLIs installed on this machine.
///
/// The search path, the install folders, and the providers' own variables (`CURSOR_AGENT_BIN`)
/// are then ignored; only a custom path from the settings is used. The render-count check sets it.
const DISABLE_CLI_SEARCH_ENV: &str = "CRESO_DISABLE_CLI_SEARCH";

/// Whether the agent CLIs installed on this machine are hidden (`CRESO_DISABLE_CLI_SEARCH=1`).
#[must_use]
pub fn cli_search_disabled() -> bool {
    env::var_os(DISABLE_CLI_SEARCH_ENV).is_some_and(|value| value == "1")
}

/// Folders searched for agent CLIs.
fn agent_dirs() -> Arc<[PathBuf]> {
    if cli_search_disabled() {
        Arc::default()
    } else {
        creso_core::search_path::enriched_dirs()
    }
}

/// The binary the provider's environment variable names.
pub(super) fn env_binary(provider: ProviderId) -> Option<PathBuf> {
    if cli_search_disabled() {
        return None;
    }
    env::var_os(provider.env_override_var())
        .as_deref()
        .and_then(|path| explicit_binary(provider, Path::new(path)))
}

/// Searches for the binary CresoEdit starts for `provider`.
pub(super) fn provider_binary(provider: ProviderId) -> binary_identity::BinarySearch {
    let extra = match provider {
        ProviderId::Claude if !cli_search_disabled() => claude_install::standalone_search_dirs(),
        _ => Vec::new(),
    };
    binary_identity::search_dirs(
        provider,
        agent_dirs().iter().chain(&extra),
        is_executable_file,
    )
}

/// Searches for the agent CLI with the file name `name`.
pub(super) fn agent_program(name: &str) -> Option<PathBuf> {
    agent_dirs()
        .iter()
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable_file(candidate))
}

#[cfg(all(test, unix))]
mod tests;
