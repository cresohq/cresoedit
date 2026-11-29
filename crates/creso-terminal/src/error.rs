//! Error types for the native terminal engine.

use thiserror::Error;

/// Errors produced by PTY setup, shell spawning, I/O, or resizing.
#[derive(Debug, Error)]
pub enum TerminalError {
    /// Failed to open a native PTY pair.
    #[error("failed to open PTY: {0}")]
    PtyOpen(String),

    /// Failed to spawn the shell process or its background reader thread.
    #[error("failed to spawn shell: {0}")]
    SpawnShell(String),

    /// Failed to write input bytes to the PTY.
    #[error("failed to write to PTY: {0}")]
    Write(#[from] std::io::Error),

    /// Failed to resize the PTY.
    #[error("failed to resize PTY: {0}")]
    Resize(String),
}
