//! The saved conversations of Live, one file each, so the user can have several and go on with
//! any of them later.

#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::live_call::LiveSpeaker;

const DIR_NAME: &str = "live-conversations";
/// Conversations kept; the ones not used for the longest time go first.
const MOST_CONVERSATIONS: usize = 100;
const LONGEST_ID: usize = 64;
const TITLE_CHARS: usize = 80;

/// One line of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveLine {
    /// Who it is from.
    pub who: LiveSpeaker,
    /// What was said.
    pub text: String,
}

/// A chat whose result the user still wants to hear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveWatchedChat {
    /// Its project.
    pub workspace_id: String,
    /// The chat.
    pub chat_id: String,
    /// Its newest message when the call sent it one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// The error it showed then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_error: Option<String>,
    /// Whether it was seen working since.
    #[serde(default)]
    pub started: bool,
}

/// A conversation as it is saved.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LiveConversation {
    /// Names it in [`crate::LiveStart::conversation_id`].
    pub id: String,
    /// The first thing the user said; set when it is saved.
    #[serde(default)]
    pub title: String,
    /// Name of the agent of the last call.
    #[serde(default)]
    pub agent: String,
    /// When something was said last.
    #[serde(default)]
    pub updated_at_secs: u64,
    /// What was said.
    #[serde(default)]
    pub lines: Vec<LiveLine>,
    /// Chats that still worked for the user when the call ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watched: Vec<LiveWatchedChat>,
    /// Results the agent had no time to tell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub news: Vec<String>,
}

impl LiveConversation {
    /// A new one.
    #[must_use]
    pub fn new(id: String) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }

    /// The first thing the user said.
    fn first_words(&self) -> Option<String> {
        let first = self
            .lines
            .iter()
            .find(|line| line.who == LiveSpeaker::You)?;
        let mut title: String = first.text.chars().take(TITLE_CHARS).collect();
        if title.len() < first.text.len() {
            title.push('…');
        }
        Some(title)
    }
}

/// A conversation in the list on the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveConversationDto {
    /// Names it in [`crate::LiveStart::conversation_id`].
    pub id: String,
    /// The first thing the user said.
    pub title: String,
    /// Name of the agent of the last call.
    pub agent: String,
    /// When something was said last.
    pub updated_at_secs: u64,
}

/// Answer of `GET /api/v1/live/conversations`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LiveConversationsResponse {
    /// The newest one first.
    pub conversations: Vec<LiveConversationDto>,
}

/// The folder with the saved conversations. Everything here blocks on the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveConversations {
    dir: PathBuf,
}

impl LiveConversations {
    /// The conversations saved next to the file `devices`.
    pub(crate) fn next_to(devices: &Path) -> Self {
        Self {
            dir: devices.with_file_name(DIR_NAME),
        }
    }

    /// The file of a conversation. IDs come from phones, so only what `CresoEdit` makes up itself
    /// is taken.
    fn path(&self, id: &str) -> Option<PathBuf> {
        let valid = !id.is_empty()
            && id.len() <= LONGEST_ID
            && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
        valid.then(|| self.dir.join(format!("{id}.json")))
    }

    /// All conversations, the newest first.
    #[must_use]
    pub fn list(&self) -> LiveConversationsResponse {
        let conversations = self
            .all()
            .into_iter()
            .map(|conversation| LiveConversationDto {
                id: conversation.id,
                title: conversation.title,
                agent: conversation.agent,
                updated_at_secs: conversation.updated_at_secs,
            });
        LiveConversationsResponse {
            conversations: conversations.collect(),
        }
    }

    fn all(&self) -> Vec<LiveConversation> {
        let files = match fs::read_dir(&self.dir) {
            Ok(files) => files,
            Err(err) => {
                if err.kind() != io::ErrorKind::NotFound {
                    warn!(%err, "Could not list the Live conversations");
                }
                return Vec::new();
            }
        };
        let mut all: Vec<LiveConversation> = files
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                let id = path.file_name()?.to_str()?.strip_suffix(".json")?;
                self.load(id)
            })
            .collect();
        all.sort_by(|a, b| (b.updated_at_secs, &b.id).cmp(&(a.updated_at_secs, &a.id)));
        all
    }

    /// The conversation `id`, if it is still there.
    #[must_use]
    pub fn load(&self, id: &str) -> Option<LiveConversation> {
        let path = self.path(id)?;
        let text = match fs::read(&path) {
            Ok(text) => text,
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound {
                    warn!(%err, path = %path.display(), "Could not read a Live conversation");
                }
                return None;
            }
        };
        match serde_json::from_slice::<LiveConversation>(&text) {
            Ok(conversation) => (conversation.id == id).then_some(conversation),
            Err(err) => {
                warn!(%err, path = %path.display(), "Could not read a Live conversation");
                None
            }
        }
    }

    /// Whether the conversation `id` is saved.
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.path(id).is_some_and(|path| path.is_file())
    }

    /// Saves `conversation` as the newest one and removes the oldest when there are too many.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn save(&self, conversation: &mut LiveConversation) -> io::Result<()> {
        let path = self
            .path(&conversation.id)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        conversation.updated_at_secs = now.map_or(0, |time| time.as_secs());
        if conversation.title.is_empty() {
            conversation.title = conversation.first_words().unwrap_or_default();
        }
        let is_new = !path.exists();
        fs::create_dir_all(&self.dir)?;
        restrict_to_user(&self.dir, 0o700)?;
        let text = serde_json::to_vec(conversation)?;
        creso_core::document::atomic_write(&path, &text)
            .map_err(|err| io::Error::other(err.to_string()))?;
        restrict_to_user(&path, 0o600)?;
        if is_new {
            for old in self.all().into_iter().skip(MOST_CONVERSATIONS) {
                self.delete(&old.id)?;
            }
        }
        Ok(())
    }

    /// Deletes the conversation `id`. One that is gone already is no error.
    ///
    /// # Errors
    /// When the file cannot be deleted.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        let Some(path) = self.path(id) else {
            return Ok(());
        };
        match fs::remove_file(path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    }
}

/// Other users of the computer have no business in here.
#[cfg(unix)]
fn restrict_to_user(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// On Windows the folder has the permissions of the user's profile.
#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "can fail on Unix")]
const fn restrict_to_user(_: &Path, _: u32) -> io::Result<()> {
    Ok(())
}
