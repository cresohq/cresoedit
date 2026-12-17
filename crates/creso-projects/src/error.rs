//! Error types for project management, file tree indexing, and filesystem watching.

use std::path::PathBuf;

use creso_core::CoreError;
use thiserror::Error;

/// Why an entry cannot be captured as an in-memory snapshot for sidebar Undo/Redo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SnapshotLimit {
    /// Entries on a remote host are not captured locally.
    #[error("files on a remote host cannot be kept")]
    RemoteProject,
    /// The entry and its contents exceed the in-memory snapshot limit.
    #[error("its contents are larger than 16 MiB")]
    TooLarge,
    /// The entry (or something inside it) is neither a file, folder, nor symbolic link.
    #[error("it contains an unsupported file type")]
    UnsupportedType,
}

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
    /// An entry could not be kept in memory, so removing it could not be redone.
    #[error("cannot keep a copy of {path} for Redo: {reason}")]
    SnapshotUnavailable {
        /// The entry that could not be captured.
        path: PathBuf,
        /// Why it could not be captured.
        reason: SnapshotLimit,
    },
    /// Failed to start or configure the filesystem watcher.
    #[error("filesystem watcher error: {0}")]
    Watcher(#[from] notify::Error),
}
