//! Errors of SSH connections and remote file operations.

use std::io;

/// Failure of an SSH connection or of a command run over it.
#[derive(Debug, thiserror::Error)]
pub enum SshError {
    /// No live connection to the host: it was never opened in this window or it dropped.
    #[error("not connected to {host}; reconnect to the host and try again")]
    NotConnected {
        /// SSH destination.
        host: String,
    },
    /// The connection to the host broke while a command ran (`ssh` exit code 255).
    #[error("the connection to {host} was lost: {detail}")]
    Disconnected {
        /// SSH destination.
        host: String,
        /// Last message of `ssh`.
        detail: String,
    },
    /// `ssh` could not log in (host key refused, authentication failed, unknown host, …).
    #[error("could not connect to {host}: {detail}")]
    ConnectFailed {
        /// SSH destination.
        host: String,
        /// Last message of `ssh`.
        detail: String,
    },
    /// The host's login shell cannot run CresoEdit's commands.
    #[error(
        "{host} uses {shell} as login shell, which CresoEdit cannot drive; use sh, bash, zsh, or fish"
    )]
    UnsupportedShell {
        /// SSH destination.
        host: String,
        /// The login shell `ssh` reported.
        shell: String,
    },
    /// A remote command ran but failed.
    #[error("{0}")]
    Remote(String),
    /// A remote command printed output CresoEdit could not read.
    #[error("unexpected reply from the host: {0}")]
    Protocol(String),
    /// The file changed on the host since it was loaded, so saving would overwrite that change.
    #[error("the file changed on the host since it was opened")]
    Conflict,
    /// The connection was closed by the user while the operation waited.
    #[error("cancelled")]
    Cancelled,
    /// Starting `ssh` or exchanging data with it failed locally.
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl SshError {
    /// Whether the error means the host is not reachable right now (retrying later may work).
    pub const fn is_connection_lost(&self) -> bool {
        matches!(self, Self::NotConnected { .. } | Self::Disconnected { .. })
    }
}

impl From<SshError> for io::Error {
    fn from(err: SshError) -> Self {
        match err {
            SshError::Io(io) => io,
            SshError::NotConnected { .. } | SshError::Disconnected { .. } => {
                Self::new(io::ErrorKind::NotConnected, err.to_string())
            }
            SshError::Remote(message) if is_not_found(&message) => {
                Self::new(io::ErrorKind::NotFound, message)
            }
            SshError::Remote(message) if is_permission_denied(&message) => {
                Self::new(io::ErrorKind::PermissionDenied, message)
            }
            other => Self::other(other.to_string()),
        }
    }
}

fn is_not_found(message: &str) -> bool {
    message.contains("No such file or directory")
}

fn is_permission_denied(message: &str) -> bool {
    message.contains("Permission denied") || message.contains("Read-only file system")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_remote_errors_to_io_kinds() {
        let not_found: io::Error =
            SshError::Remote("cat: /x: No such file or directory".into()).into();
        assert_eq!(not_found.kind(), io::ErrorKind::NotFound);
        let denied: io::Error = SshError::Remote("sh: /x: Permission denied".into()).into();
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
        let lost: io::Error = SshError::NotConnected { host: "h".into() }.into();
        assert_eq!(lost.kind(), io::ErrorKind::NotConnected);
        assert!(lost.to_string().contains("not connected to h"));
        assert!(SshError::NotConnected { host: "h".into() }.is_connection_lost());
        assert!(!SshError::Conflict.is_connection_lost());
    }
}
