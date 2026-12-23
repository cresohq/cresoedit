//! Error types for the pure-Rust multi-agent CLI engine.

use thiserror::Error;

use crate::ProviderId;

/// Errors produced by `creso-agents` during CLI discovery, installation, protocol I/O, or session control.
#[derive(Debug, Error)]
pub enum AgentError {
    /// Required provider CLI binary could not be located.
    #[error("{0} CLI is not installed — install it from Settings → Providers")]
    NotInstalled(ProviderId),
    /// Provider requires user authentication before creating sessions.
    #[error("{0} requires sign-in: {1}")]
    AuthRequired(ProviderId, String),
    /// Failed to spawn or communicate with a subprocess.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Failed to serialize or parse a JSON-RPC or configuration payload.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// Protocol-level error returned by an agent server or malformed response.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// Backend process exited unexpectedly.
    #[error("agent process exited unexpectedly ({0})")]
    ProcessExited(String),
    /// Operation timed out waiting for a CLI or server response.
    #[error("timed out waiting for {0}")]
    Timeout(String),
    /// Requested session ID does not exist in the hub.
    #[error("unknown agent session #{0}")]
    UnknownSession(u64),
    /// Invalid or missing account profile.
    #[error("invalid account profile: {0}")]
    InvalidProfile(String),
    /// An account set to use an API key, but none is stored.
    #[error(
        "No {0} API key is stored. Set one in Settings → Providers, or turn off “Use API key” for this account."
    )]
    MissingApiKey(ProviderId),
    /// The provider refused the stored API key (invalid, revoked, or out of credit).
    #[error(
        "The {0} API key was rejected: it is invalid, revoked, or out of credit. Set a new key in Settings → Providers."
    )]
    RejectedApiKey(ProviderId),
    /// An API key that is empty, too long, or spans several lines.
    #[error("Enter the API key as a single line")]
    InvalidApiKey,
    /// A chat on Ollama cannot start (server unreachable, no models); the message is for the chat.
    #[error("{0}")]
    Ollama(String),
    /// A custom server cannot be set up or used (invalid address, unreachable, refused key, no
    /// models); the message is for the user.
    #[error("{0}")]
    CustomServer(String),
    /// Operation is not supported by this provider or active backend.
    #[error("unsupported operation: {0}")]
    Unsupported(String),
    /// Persistent file uses an unsupported `schema_version`.
    #[error("unsupported schema_version {found} (expected {expected})")]
    UnsupportedSchema {
        /// Version found in the file.
        found: u32,
        /// Version this build understands.
        expected: u32,
    },
}
