//! What can go wrong with the chat files. The interface words it for the user.

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::CHAT_FILES_FORMAT;

/// Why something could not be done with the chat files. What was saved before is still there.
#[derive(Debug, Error)]
pub enum ChatFilesError {
    /// Another program writes the chats at the moment.
    #[error("another program is writing the chats in {}", .0.display())]
    InUse(PathBuf),
    /// A newer version wrote the folder or this file. Nothing was changed.
    #[error(
        "the chats were saved by a newer version (format {found}, this one knows \
         {CHAT_FILES_FORMAT}): update CresoEdit"
    )]
    UpdateNeeded {
        /// Format found on disk.
        found: u32,
    },
    /// The chat's file cannot be read. It was set aside with its content.
    #[error("{0}")]
    Damaged(ChatFileProblem),
    /// There is no such chat.
    #[error("chat {0} is not saved")]
    Missing(String),
    /// The chat belongs to a provider this version does not know. It is kept as it is.
    #[error("chat {chat_id} belongs to the unknown provider {provider}")]
    UnknownProvider {
        /// The chat.
        chat_id: String,
        /// Its provider as saved.
        provider: String,
    },
    /// The message to be sent is not in the chat that was to be saved.
    #[error("message {message_id} is not in chat {chat_id}")]
    MissingMessage {
        /// The chat.
        chat_id: String,
        /// The message looked for.
        message_id: u64,
    },
    /// Reading or writing failed, for example because the disk is full.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// What the operating system said.
        source: io::Error,
    },
    /// A chat could not be written as JSON.
    #[error("the chat cannot be saved: {0}")]
    Json(#[from] serde_json::Error),
}

/// Something the user has to hear about although the operation went on.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}: {detail}", path.display())]
pub struct ChatFileProblem {
    /// The file it is about, where it was found.
    pub path: PathBuf,
    /// The chat, when it is known.
    pub chat_id: Option<String>,
    /// What happened to the file.
    pub kind: ProblemKind,
    /// The cause, for the log and for details.
    pub detail: String,
}

/// What happened to a file with a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemKind {
    /// It is damaged and was moved here with its content.
    SetAside(PathBuf),
    /// It is in the old folder and all or part of it is damaged. It was not changed.
    OldDamaged,
    /// It could not be read this time and is tried again next time.
    Unreadable,
    /// A newer version wrote it. It was not changed.
    Newer,
}

/// Adds the path to an I/O error.
pub(super) trait At<T> {
    fn at(self, path: &Path) -> Result<T, ChatFilesError>;
}

impl<T> At<T> for io::Result<T> {
    fn at(self, path: &Path) -> Result<T, ChatFilesError> {
        self.map_err(|source| ChatFilesError::Io {
            path: path.to_path_buf(),
            source,
        })
    }
}
