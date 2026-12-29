//! One chat on disk: a line with everything a list shows, then the messages.
//!
//! ```text
//! {"format":1,"id":"claude-1-1","chat":{"title":"…",…},"messages":300,…}
//! {"messages":[…],"queue":{…}}
//! ```
//!
//! A list reads only the first line. Changing the title or the archive leaves the rest as it is.

use std::fs::File;
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::carry::{carry, carry_fields};
use super::disk::Prepared;
use super::error::ChatFilesError;
use super::shape::Shape;
use super::{CHAT_FILES_FORMAT, ChatFiles};
use crate::{ChatMessage, ProviderId, StoredChat, StoredPromptQueue};

/// Longest first line that is read. A file without a line break is damaged.
const MAX_HEADER_BYTES: u64 = 16 * 1024 * 1024;

/// The first line of a chat file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Header {
    pub(super) format: u32,
    pub(super) id: String,
    /// Set on the file that stays of a deleted chat, so that it is not taken over again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) deleted: bool,
    /// The saved chat without its messages and queue, with fields this version does not know.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub(super) chat: Map<String, Value>,
    #[serde(default)]
    pub(super) messages: usize,
    #[serde(default)]
    pub(super) queued: usize,
    #[serde(default)]
    pub(super) scheduled: usize,
    /// Nothing of the queue is sent until the user says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) queue_paused: bool,
    /// Messages that were about to go to the agent and that it did not confirm.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) being_sent: Vec<u64>,
    /// [`Shape::conversation`] of the messages below.
    #[serde(default)]
    pub(super) conversation: String,
    /// The chat this one is the older version's continuation of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) copy_of: Option<String>,
    /// Where it was taken over from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) origin: Option<Origin>,
    /// Fields of newer versions.
    #[serde(flatten)]
    pub(super) other: Map<String, Value>,
}

/// What was taken over from the old folder for a chat.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Origin {
    /// The chat's id in the old folder.
    pub(super) id: String,
    /// 1 for the chat itself, higher for copies made because it went on in both places.
    pub(super) copy: u32,
    /// Fingerprint of exactly what the old folder had.
    pub(super) version: String,
    /// [`Shape::conversation`] of what was taken over.
    pub(super) conversation: String,
    /// Place in the old list, for chats of the same second.
    #[serde(default)]
    pub(super) position: usize,
    /// Whether the chat was saved here since, even without a new message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) saved: bool,
    /// What the user can change without writing in the chat, as it was in the old folder.
    pub(super) labels: Labels,
    /// Fields of newer versions.
    #[serde(flatten)]
    pub(super) other: Map<String, Value>,
}

/// What the user can change about a chat without writing in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Labels {
    #[serde(default)]
    title: String,
    #[serde(default)]
    title_locked: bool,
    #[serde(default)]
    marked: bool,
    #[serde(default)]
    archived: bool,
}

impl Labels {
    pub(super) fn of(chat: &Map<String, Value>) -> Self {
        let flag = |key| chat.get(key).and_then(Value::as_bool).unwrap_or(false);
        Self {
            title: chat
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            title_locked: flag("title_locked"),
            marked: flag("marked"),
            archived: flag("archived"),
        }
    }

    pub(super) fn title(&self) -> &str {
        &self.title
    }

    /// Repeats in `chat` what the user changed from `before` to `self`.
    pub(super) fn apply_changes(&self, before: &Self, chat: &mut Map<String, Value>) {
        let mut set = |key: &str, value: Value| {
            chat.insert(key.to_owned(), value);
        };
        if (&self.title, self.title_locked) != (&before.title, before.title_locked) {
            set("title", self.title.clone().into());
            set("title_locked", self.title_locked.into());
        }
        if self.marked != before.marked {
            set("marked", self.marked.into());
        }
        if self.archived != before.archived {
            set("archived", self.archived.into());
        }
    }
}

/// The messages and the queue, everything after the first line.
#[derive(Deserialize)]
pub(super) struct Body {
    pub(super) messages: Vec<Arc<ChatMessage>>,
    #[serde(default)]
    pub(super) queue: StoredPromptQueue,
}

#[derive(Serialize)]
struct BorrowedBody<'a> {
    messages: &'a [Arc<ChatMessage>],
    #[serde(skip_serializing_if = "StoredPromptQueue::is_empty")]
    queue: &'a StoredPromptQueue,
}

/// Why a chat file could not be read.
pub(super) enum Unread {
    Missing,
    Newer(u32),
    Damaged(String),
    Io(std::io::Error),
}

impl From<serde_json::Error> for Unread {
    fn from(err: serde_json::Error) -> Self {
        Self::Damaged(err.to_string())
    }
}

impl From<std::io::Error> for Unread {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            ErrorKind::NotFound => Self::Missing,
            // The text is not UTF-8.
            ErrorKind::InvalidData => Self::Damaged(err.to_string()),
            _ => Self::Io(err),
        }
    }
}

/// Reads the first line of a chat file.
pub(super) fn read_header(path: &Path) -> Result<Header, Unread> {
    read_first_line(&mut BufReader::new(File::open(path)?))
}

/// Reads a chat file. The rest after the first line is not looked at.
pub(super) fn read_parts(path: &Path) -> Result<(Header, String), Unread> {
    let mut reader = BufReader::new(File::open(path)?);
    let header = read_first_line(&mut reader)?;
    let mut body = String::new();
    reader.read_to_string(&mut body)?;
    Ok((header, body))
}

fn read_first_line(reader: &mut BufReader<File>) -> Result<Header, Unread> {
    #[derive(Deserialize)]
    struct Format {
        format: u32,
    }
    let mut line = Vec::new();
    reader
        .by_ref()
        .take(MAX_HEADER_BYTES)
        .read_until(b'\n', &mut line)?;
    // The number first: the rest may look different in a newer version.
    let Format { format } = serde_json::from_slice(&line)?;
    if format > CHAT_FILES_FORMAT {
        return Err(Unread::Newer(format));
    }
    if line.last() != Some(&b'\n') {
        return Err(Unread::Damaged(String::from("the file ends too early")));
    }
    Ok(serde_json::from_slice(&line)?)
}

/// The provider of a chat, when this version does not know it.
pub(super) fn unknown_provider(chat: &Map<String, Value>) -> Option<&str> {
    chat.get("provider")
        .and_then(Value::as_str)
        .filter(|provider| ProviderId::from_stored_key(provider).is_none())
}

/// The chat without messages and queue.
pub(super) fn parse_details(chat: &Map<String, Value>) -> Result<StoredChat, serde_json::Error> {
    let mut chat = chat.clone();
    chat.insert(String::from("messages"), Value::Array(Vec::new()));
    serde_json::from_value(Value::Object(chat))
}

/// The counterpart of [`parse_details`].
pub(super) fn details_of(chat: &StoredChat) -> Result<Map<String, Value>, serde_json::Error> {
    let details = StoredChat {
        messages: Vec::new(),
        queue: StoredPromptQueue::default(),
        ..chat.clone()
    };
    let Value::Object(mut fields) = serde_json::to_value(details)? else {
        return Err(serde::ser::Error::custom("a chat is not an object"));
    };
    fields.remove("messages");
    Ok(fields)
}

/// The messages and queue of `chat` as they are saved.
pub(super) fn body_of(
    messages: &[Arc<ChatMessage>],
    queue: &StoredPromptQueue,
) -> Result<String, serde_json::Error> {
    serde_json::to_string(&BorrowedBody { messages, queue })
}

/// A chat file taken apart, to put its unknown fields into the next version of it.
pub(super) struct Previous {
    details: (Map<String, Value>, Map<String, Value>),
    body: (Value, Value),
}

impl Previous {
    /// Reads what this version understands of a chat. Fails when that is not a chat.
    pub(super) fn new(chat: Map<String, Value>, body: &str) -> Result<Self, serde_json::Error> {
        let understood = details_of(&parse_details(&chat)?)?;
        let Body { messages, queue } = serde_json::from_str(body)?;
        let known = serde_json::from_str(&body_of(&messages, &queue)?)?;
        Ok(Self {
            details: (chat, understood),
            body: (serde_json::from_str(body)?, known),
        })
    }

    /// Whether this version understands everything in it.
    pub(super) fn is_plain(&self) -> bool {
        self.details.0 == self.details.1 && self.body.0 == self.body.1
    }

    /// Adds what was not understood to the next version of the chat.
    pub(super) fn carry_into(
        &self,
        chat: &mut Map<String, Value>,
        body: &mut String,
    ) -> Result<(), serde_json::Error> {
        carry_fields(&self.details.0, &self.details.1, chat);
        let mut next: Value = serde_json::from_str(body)?;
        carry(&self.body.0, &self.body.1, &mut next);
        *body = serde_json::to_string(&next)?;
        Ok(())
    }
}

impl Header {
    /// Sets the counts and the fingerprint.
    pub(super) fn describe(&mut self, shape: &Shape) {
        self.messages = shape.messages;
        self.queued = shape.queued;
        self.scheduled = shape.scheduled;
        self.conversation.clone_from(&shape.conversation);
    }
}

impl ChatFiles {
    /// Writes a chat file whose `body` belongs to `header`.
    pub(super) fn write_chat(
        &self,
        path: &Path,
        header: &Header,
        body: &str,
    ) -> Result<(), ChatFilesError> {
        let first = first_line(header)?;
        self.write(path, |file| fill(file, &first, body))
    }

    /// The same for several files, see [`Batch`](super::disk::Batch).
    pub(super) fn prepare_chat(
        &self,
        path: &Path,
        header: &Header,
        body: &str,
    ) -> Result<Prepared, ChatFilesError> {
        let first = first_line(header)?;
        self.prepare(path, |file| fill(file, &first, body))
    }
}

fn first_line(header: &Header) -> Result<Vec<u8>, serde_json::Error> {
    let mut line = serde_json::to_vec(header)?;
    line.push(b'\n');
    Ok(line)
}

fn fill(file: &mut File, first: &[u8], body: &str) -> std::io::Result<()> {
    file.write_all(first)?;
    file.write_all(body.as_bytes())
}
