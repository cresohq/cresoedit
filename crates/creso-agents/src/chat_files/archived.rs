//! Archived chats: what a list shows, and reading one from its file.
//!
//! Reading needs no [`ChatFiles`](super::ChatFiles): a file is only ever replaced as a whole, so
//! programs that do not write the chats can read them too.

use std::fmt;
use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::error::{At as _, ChatFileProblem, ChatFilesError, ProblemKind};
use super::file::{self, Body, Header, Unread};
use super::ops::{ChatSummary, SavedChat};
use crate::{ChatMessageRole, ExternalTool, ProviderId, StoredChat};

/// An archived chat without its messages. [`Self::load`] reads them.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ArchivedChat {
    /// Stable identifier, unique within the project.
    pub id: String,
    /// Provider owning the chat.
    pub provider: ProviderId,
    /// Name of the account profile.
    pub profile_label: String,
    /// Title.
    pub title: String,
    /// Whether the user chose the title.
    pub title_locked: bool,
    /// Model last used in this chat.
    pub model_id: Option<String>,
    /// Number of messages.
    pub message_count: usize,
    /// Last change in seconds since the Unix epoch.
    pub updated_at_secs: u64,
    /// The chat this one is a copy of, see [`SavedChat::copy_of`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_of: Option<String>,
    /// External tool this chat was imported from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<ExternalTool>,
    /// The file it is read from.
    file: PathBuf,
}

impl fmt::Debug for ArchivedChat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchivedChat")
            .field("id", &self.id)
            .field("messages", &self.message_count)
            .finish_non_exhaustive()
    }
}

/// The searchable part of a saved message: who wrote it and its text.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SearchMessage {
    /// Author of the message.
    pub role: ChatMessageRole,
    /// Main text of the message.
    #[serde(default)]
    pub text: String,
}

impl ArchivedChat {
    /// The entry for `chat`, which is or will be saved in `file`.
    #[must_use]
    pub fn new(chat: &StoredChat, copy_of: Option<String>, file: PathBuf) -> Self {
        Self {
            id: chat.id.clone(),
            provider: chat.provider,
            profile_label: chat.profile_label.clone(),
            title: crate::clamp_chat_title(&chat.title),
            title_locked: chat.title_locked,
            model_id: chat.model_id.clone(),
            message_count: chat.messages.len(),
            updated_at_secs: chat.updated_at_secs,
            copy_of,
            imported_from: chat.imported_from.as_ref().map(|origin| origin.tool),
            file,
        }
    }

    /// Reads the chat with its messages. Blocks: call it on a background thread.
    ///
    /// # Errors
    ///
    /// [`ChatFilesError::Missing`] when it is not there or not archived any more, and errors about
    /// a file that cannot be read. The file stays as it is.
    pub fn load(&self) -> Result<SavedChat, ChatFilesError> {
        let (header, body) = file::read_parts(&self.file).map_err(|why| self.unread(why))?;
        self.check(&header)?;
        let mut chat =
            file::parse_details(&header.chat).map_err(|err| self.unread(Unread::from(err)))?;
        let body: Body =
            serde_json::from_str(&body).map_err(|err| self.unread(Unread::from(err)))?;
        // Archived while a subagent worked: it ended with the chat.
        chat.messages = crate::delegation::settle_interrupted_runs(body.messages);
        chat.queue = body.queue;
        chat.queue.resume &= !header.queue_paused;
        Ok(SavedChat {
            chat,
            being_sent: header.being_sent,
            queue_paused: header.queue_paused,
            copy_of: header.copy_of,
        })
    }

    /// Reads only who wrote what, for searching the chat. Tool calls, thinking, and attachments are
    /// skipped. Blocks: call it on a background thread.
    ///
    /// # Errors
    ///
    /// As [`Self::load`].
    pub fn load_search_text(&self) -> Result<Vec<SearchMessage>, ChatFilesError> {
        #[derive(Deserialize)]
        struct Text {
            #[serde(default)]
            messages: Vec<SearchMessage>,
        }
        let header = file::read_header(&self.file).map_err(|why| self.unread(why))?;
        self.check(&header)?;
        let mut reader = BufReader::new(File::open(&self.file).at(&self.file)?);
        reader.skip_until(b'\n').at(&self.file)?;
        let text: Text =
            serde_json::from_reader(reader).map_err(|err| self.unread(Unread::from(err)))?;
        Ok(text.messages)
    }

    /// The file it is read from.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }

    fn check(&self, header: &Header) -> Result<(), ChatFilesError> {
        let archived = header
            .chat
            .get("archived")
            .and_then(serde_json::Value::as_bool);
        if header.deleted || header.id != self.id || archived != Some(true) {
            return Err(ChatFilesError::Missing(self.id.clone()));
        }
        if let Some(provider) = file::unknown_provider(&header.chat) {
            return Err(ChatFilesError::UnknownProvider {
                chat_id: self.id.clone(),
                provider: provider.to_owned(),
            });
        }
        Ok(())
    }

    fn unread(&self, why: Unread) -> ChatFilesError {
        match why {
            Unread::Missing => ChatFilesError::Missing(self.id.clone()),
            Unread::Newer(found) => ChatFilesError::UpdateNeeded { found },
            // Only the program that writes the chats sets it aside.
            Unread::Damaged(detail) => ChatFilesError::Damaged(ChatFileProblem {
                path: self.file.clone(),
                chat_id: Some(self.id.clone()),
                kind: ProblemKind::Unreadable,
                detail,
            }),
            Unread::Io(source) => ChatFilesError::Io {
                path: self.file.clone(),
                source,
            },
        }
    }
}

impl From<ChatSummary> for ArchivedChat {
    fn from(chat: ChatSummary) -> Self {
        Self {
            id: chat.id,
            provider: chat.provider,
            profile_label: chat.profile_label,
            title: chat.title,
            title_locked: chat.title_locked,
            model_id: chat.model_id,
            message_count: chat.message_count,
            updated_at_secs: chat.updated_at_secs,
            copy_of: chat.copy_of,
            imported_from: chat.imported_from,
            file: chat.file,
        }
    }
}
