//! Workspace trust for the Cursor CLI.
//!
//! Since the CLI update of 2026-12-14 `agent acp` refuses sessions in a folder that was never
//! trusted. The `--trust` flag only takes effect for the working directory the process starts in,
//! so trusting means starting the CLI once in the project folder.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::AgentError;

/// Guidance for Cursor's trust refusal in both new sessions and readiness checks.
pub(crate) const WORKSPACE_TRUST_HINT: &str =
    "Workspace Trust Required. Run `agent` once in the project folder and trust it.";

/// Whether `message` is the Cursor CLI's "workspace is not trusted" refusal.
#[must_use]
pub fn is_workspace_trust_error(message: &str) -> bool {
    message.contains("Workspace Trust Required")
}

/// Trusts `cwd` for the Cursor CLI at `binary` by starting it there with `--trust`.
///
/// The CLI records the trust on startup and exits once its input is closed. Blocks until it
/// exits, so call it off the UI thread.
///
/// # Errors
/// Returns an error when the CLI cannot be started or exits with a failure status.
pub fn trust_workspace(binary: &Path, cwd: &Path) -> Result<(), AgentError> {
    let mut command = Command::new(binary);
    creso_core::child_env::hide_console(&mut command);
    let status = command
        .args(["--trust", "acp"])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(AgentError::ProcessExited(format!("{status}")))
    }
}

#[cfg(all(test, unix))]
mod tests;
