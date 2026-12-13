//! Error type for `gh` invocations.

use thiserror::Error;

/// Failure while running or parsing a `gh` command.
#[derive(Debug, Error)]
pub enum GhError {
    /// The `gh` binary was not found on `PATH` or in the usual install folders.
    #[error("GitHub CLI (gh) is not installed")]
    NotInstalled,
    /// `gh` is installed but no GitHub account is signed in.
    #[error("GitHub CLI is not signed in — run `gh auth login`")]
    NotSignedIn,
    /// `gh` exited with an error.
    #[error("gh {command} failed: {message}")]
    Command {
        /// The `gh` subcommand that failed (e.g. `pr list`).
        command: String,
        /// Trimmed stderr (or stdout when stderr was empty).
        message: String,
    },
    /// `gh` did not finish in time and was killed.
    #[error("gh {0} timed out")]
    Timeout(String),
    /// The caller cancelled the command (e.g. the view was closed) and `gh` was stopped.
    #[error("gh {0} was cancelled")]
    Cancelled(String),
    /// Process spawn or pipe failure.
    #[error("could not run gh: {0}")]
    Io(#[from] std::io::Error),
    /// `gh` printed JSON that does not match the expected shape.
    #[error("unexpected gh output: {0}")]
    Json(#[from] serde_json::Error),
    /// Invalid argument rejected before calling `gh`.
    #[error("{0}")]
    Invalid(String),
}

impl GhError {
    /// Builds a [`GhError::Command`] from a failed invocation.
    pub(crate) fn command(args: &[&str], stdout: &str, stderr: &str) -> Self {
        let command = args.iter().take(2).copied().collect::<Vec<_>>().join(" ");
        let message = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        let message = message.lines().take(6).collect::<Vec<_>>().join("\n");
        if looks_signed_out(&message) {
            return Self::NotSignedIn;
        }
        Self::Command { command, message }
    }
}

/// `gh` prints this family of messages when no account is configured.
fn looks_signed_out(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("gh auth login") || lower.contains("not logged into any github hosts")
}

#[cfg(test)]
mod tests {
    use super::GhError;

    #[test]
    fn command_errors_keep_the_subcommand_and_stderr() {
        let err = GhError::command(&["pr", "list", "--json", "x"], "", "  boom\n");
        assert_eq!(err.to_string(), "gh pr list failed: boom");
    }

    #[test]
    fn signed_out_messages_map_to_not_signed_in() {
        let err = GhError::command(
            &["pr", "list"],
            "",
            "To get started with GitHub CLI, please run:  gh auth login",
        );
        assert!(matches!(err, GhError::NotSignedIn));
    }

    #[test]
    fn stdout_is_used_when_stderr_is_empty() {
        let err = GhError::command(&["issue", "edit"], "no such label", "");
        assert_eq!(err.to_string(), "gh issue edit failed: no such label");
    }
}
