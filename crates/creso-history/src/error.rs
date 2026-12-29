//! Errors reported by the local history store.

use std::io;

use thiserror::Error;

/// A local history operation failed.
#[derive(Debug, Error)]
pub enum HistoryError {
    /// Reading or writing history data or project files failed.
    #[error("Local history I/O: {0}")]
    Io(#[from] io::Error),
    /// A history log record could not be encoded.
    #[error("Local history record: {0}")]
    Encode(#[from] serde_json::Error),
    /// The requested version is not (or no longer) stored.
    #[error("This version is no longer in the local history")]
    MissingVersion,
    /// Another program records this project right now: the editor that shows it, or the chat
    /// manager while no editor does.
    #[error("The local history of this project is in use by another program")]
    InUse,
    /// The path is outside the project or cannot be tracked safely.
    #[error("{0}")]
    UnsafePath(String),
}
