//! What can go wrong with the saved chats, as codes. The interface words them and says what to do.

use std::fmt;
use std::path::PathBuf;

use creso_agents::chat_files::{ChatFileProblem, ChatFilesError, ProblemKind};
use serde::{Deserialize, Serialize};

/// Why chats could not be read or saved.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreError {
    /// Another program writes the chats at the moment.
    InUse,
    /// A newer version saved them.
    NewerVersion,
    /// The disk is full.
    DiskFull,
    /// The user may not read or write this file or folder.
    NoAccess(PathBuf),
    /// The file is damaged. It was kept with its content.
    Damaged(PathBuf),
    /// What the operating system said.
    Other(String),
}

impl From<&ChatFilesError> for StoreError {
    fn from(error: &ChatFilesError) -> Self {
        use std::io::ErrorKind;
        match error {
            ChatFilesError::InUse(_) => Self::InUse,
            ChatFilesError::UpdateNeeded { .. } | ChatFilesError::UnknownProvider { .. } => {
                Self::NewerVersion
            }
            ChatFilesError::Damaged(problem) => Self::Damaged(match &problem.kind {
                ProblemKind::SetAside(kept) => kept.clone(),
                _ => problem.path.clone(),
            }),
            ChatFilesError::Io { path, source } => match source.kind() {
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::DiskFull,
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
                    Self::NoAccess(path.clone())
                }
                _ => Self::Other(error.to_string()),
            },
            ChatFilesError::Missing(_)
            | ChatFilesError::MissingMessage { .. }
            | ChatFilesError::Json(_) => Self::Other(error.to_string()),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => formatter.write_str("another program is writing the chats"),
            Self::NewerVersion => {
                formatter.write_str("a newer version of CresoEdit saved the chats")
            }
            Self::DiskFull => formatter.write_str("the disk is full"),
            Self::NoAccess(path) => write!(formatter, "no access to {}", path.display()),
            Self::Damaged(path) => write!(formatter, "{} is damaged", path.display()),
            Self::Other(reason) => formatter.write_str(reason),
        }
    }
}

/// Something about the saved chats of a project the user has to hear about although the others are
/// there.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreProblem {
    /// The file of a chat is damaged and was moved to `kept`.
    SetAside { chat: Option<String>, kept: PathBuf },
    /// A file of an earlier version is damaged; what could be read was taken over.
    OldDamaged { file: PathBuf },
    /// A file could not be read this time.
    Unreadable { file: PathBuf, reason: String },
    /// A newer version saved this file, or this chat of a provider only that one knows.
    Newer { chat: Option<String>, file: PathBuf },
    /// The last changes of a chat are not saved. They are tried again.
    NotSaved { chat: String, error: StoreError },
    /// The chats of earlier versions could not be taken over completely. It goes on next time.
    NotTakenOver(StoreError),
}

impl From<ChatFileProblem> for StoreProblem {
    fn from(problem: ChatFileProblem) -> Self {
        let ChatFileProblem {
            path: file,
            chat_id: chat,
            kind,
            detail: reason,
        } = problem;
        match kind {
            ProblemKind::SetAside(kept) => Self::SetAside { chat, kept },
            ProblemKind::OldDamaged => Self::OldDamaged { file },
            ProblemKind::Unreadable => Self::Unreadable { file, reason },
            ProblemKind::Newer => Self::Newer { chat, file },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use super::*;

    #[test]
    fn the_user_can_act_on_common_io_errors() {
        let path = PathBuf::from("/chats/a.json");
        let of = |kind: ErrorKind| {
            StoreError::from(&ChatFilesError::Io {
                path: path.clone(),
                source: Error::from(kind),
            })
        };
        assert_eq!(of(ErrorKind::StorageFull), StoreError::DiskFull);
        assert_eq!(of(ErrorKind::QuotaExceeded), StoreError::DiskFull);
        let denied = StoreError::NoAccess(path.clone());
        assert_eq!(of(ErrorKind::PermissionDenied), denied);
        assert_eq!(of(ErrorKind::ReadOnlyFilesystem), denied);
        assert!(matches!(of(ErrorKind::TimedOut), StoreError::Other(_)));
    }
}
