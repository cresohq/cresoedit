//! Error types for project management, file tree indexing, and filesystem watching.

use std::path::PathBuf;

use creso_core::CoreError;
use thiserror::Error;

/// Domain errors returned by `creso-projects`.
#[derive(Debug, Error)]
pub enum ProjectError {
    /// The provided path does not exist or is not a directory.
    #[error("path is not a valid directory: {0}")]
    InvalidDirectory(PathBuf),
    /// A file or directory name was empty or contained forbidden path separators.
    #[error("invalid entry name: {0}")]
    InvalidEntryName(String),
    /// Refused to modify or delete a path outside the active project root.
    #[error("path escapes project root: {0}")]
    OutsideProjectRoot(PathBuf),
    /// The target path already exists.
    #[error("entry already exists: {0}")]
    AlreadyExists(PathBuf),
    /// A core atomic persistence operation failed.
    #[error(transparent)]
    Core(#[from] CoreError),
    /// A filesystem I/O error occurred.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Failed to enumerate a directory for the file explorer.
    #[error("directory listing error: {0}")]
    ExplorerListing(#[from] ignore::Error),
    /// Failed to serialize `projects.toml`.
    #[error("failed to serialize project store: {0}")]
    Serialize(#[from] toml::ser::Error),
    /// Failed to deserialize `projects.toml`.
    #[error("failed to parse project store: {0}")]
    Deserialize(#[from] toml::de::Error),
    /// A remote project cannot be watched: its host is not connected or the helper is missing.
    #[error("watching for outside changes is unavailable: {0}")]
    RemoteWatchUnavailable(String),
    /// Failed to start or configure the filesystem watcher.
    #[error("filesystem watcher error: {0}")]
    Watcher(#[from] notify::Error),
}
