//! Metadata index and independently readable transcripts for the workspace chat archive.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use creso_core::hash::fnv1a;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tracing::warn;

use super::foreign::{Entry, WithForeign, parse_entry};
use super::{StoredChat, WorkspaceChatStore, clamp_chat_title, write_json_atomic};
use crate::{AgentError, ChatMessageRole, ProviderId};

const INDEX_VERSION: u32 = 1;
static TRANSCRIPT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct TranscriptId {
    chat_hash: u64,
    timestamp: u64,
    process: u32,
    sequence: u64,
}

impl TranscriptId {
    fn new(chat_id: &str) -> Self {
        Self {
            chat_hash: fnv1a(chat_id.as_bytes()),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|duration| u64::try_from(duration.as_nanos()).ok())
                .unwrap_or_default(),
            process: std::process::id(),
            sequence: TRANSCRIPT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub(crate) fn path(self, directory: &Path) -> PathBuf {
        directory.join(format!(
            "{:016x}-{:016x}-{:08x}-{:016x}.json",
            self.chat_hash, self.timestamp, self.process, self.sequence
        ))
    }
}

/// A lightweight archive entry and a handle for loading its full conversation on demand.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivedChat {
    /// Stable local chat identifier.
    pub id: String,
    /// Provider owning the chat.
    pub provider: ProviderId,
    /// Display label for the chat's profile.
    pub profile_label: String,
    /// Human-readable chat title.
    pub title: String,
    /// Whether a user chose the title.
    pub title_locked: bool,
    /// Model last used in this chat.
    pub model_id: Option<String>,
    /// Number of saved messages.
    pub message_count: usize,
    /// Time of the last modification in seconds since the Unix epoch.
    pub updated_at_secs: u64,
    transcript: TranscriptId,
    /// Shared with snapshots so a new chat is readable immediately and its messages can be
    /// released everywhere once the transcript and its index entry have been stored.
    #[serde(skip)]
    pending: Option<Arc<Mutex<Option<Arc<StoredChat>>>>>,
}

impl ArchivedChat {
    pub(super) fn pending(chat: StoredChat) -> Self {
        let mut entry = Self::from_chat(&chat, TranscriptId::new(&chat.id));
        entry.pending = Some(Arc::new(Mutex::new(Some(Arc::new(chat)))));
        entry
    }

    fn from_chat(chat: &StoredChat, transcript: TranscriptId) -> Self {
        Self {
            id: chat.id.clone(),
            provider: chat.provider,
            profile_label: chat.profile_label.clone(),
            title: clamp_chat_title(&chat.title),
            title_locked: chat.title_locked,
            model_id: chat.model_id.clone(),
            message_count: chat.messages.len(),
            updated_at_secs: chat.updated_at_secs,
            transcript,
            pending: None,
        }
    }

    /// Returns whether both entries describe the same saved version of the chat.
    #[must_use]
    pub fn same_version(&self, other: &Self) -> bool {
        self.id == other.id
            && self.transcript == other.transcript
            && self.updated_at_secs == other.updated_at_secs
            && self.title == other.title
            && self.title_locked == other.title_locked
    }

    /// Hashes the identity and metadata of this saved version.
    pub fn hash_version(&self, hasher: &mut impl Hasher) {
        self.transcript.hash(hasher);
        self.id.hash(hasher);
        self.provider.hash(hasher);
        self.profile_label.hash(hasher);
        self.title.hash(hasher);
        self.title_locked.hash(hasher);
        self.model_id.hash(hasher);
        self.message_count.hash(hasher);
        self.updated_at_secs.hash(hasher);
    }

    /// Reads this chat from the default workspace storage directory. Run on a background worker.
    ///
    /// # Errors
    ///
    /// Returns an error if the transcript cannot be read or does not match the entry.
    pub fn load_for_workspace(&self, cwd: &Path) -> Result<StoredChat, AgentError> {
        self.load_from(&WorkspaceChatStore::default_store_dir(), cwd)
    }

    /// Reads this chat from a specific storage directory. Run on a background worker.
    ///
    /// # Errors
    ///
    /// Returns an error if the transcript cannot be read or does not match the entry.
    pub fn load_from(&self, store_dir: &Path, cwd: &Path) -> Result<StoredChat, AgentError> {
        let mut chat: StoredChat = if let Some(chat) = self.pending_chat()? {
            (*chat).clone()
        } else {
            let directory = transcript_directory(store_dir, cwd);
            let reader = BufReader::new(File::open(self.transcript.path(&directory))?);
            serde_json::from_reader(reader)?
        };
        if chat.id != self.id || chat.messages.len() != self.message_count {
            return Err(AgentError::Protocol(format!(
                "Archive transcript does not match chat {}",
                self.id
            )));
        }
        // Archived while a subagent worked: it ended with the chat.
        chat.messages = crate::delegation::settle_interrupted_runs(chat.messages);
        chat.archived = true;
        chat.title.clone_from(&self.title);
        chat.title_locked = self.title_locked;
        chat.updated_at_secs = self.updated_at_secs;
        Ok(chat)
    }

    /// Reads only the role and text of this chat's messages, for searching it, from the default
    /// workspace storage directory. Run on a background worker.
    ///
    /// # Errors
    ///
    /// Returns an error if the transcript cannot be read or does not match the entry.
    pub fn load_search_text_for_workspace(
        &self,
        cwd: &Path,
    ) -> Result<Vec<SearchMessage>, AgentError> {
        self.load_search_text_from(&WorkspaceChatStore::default_store_dir(), cwd)
    }

    /// Reads only the role and text of this chat's messages from a specific storage directory.
    /// Tool calls, thinking, and attachments are skipped while parsing. Run on a background
    /// worker.
    ///
    /// # Errors
    ///
    /// Returns an error if the transcript cannot be read or does not match the entry.
    pub fn load_search_text_from(
        &self,
        store_dir: &Path,
        cwd: &Path,
    ) -> Result<Vec<SearchMessage>, AgentError> {
        let transcript = if let Some(chat) = self.pending_chat()? {
            SearchTranscript {
                id: chat.id.clone(),
                messages: chat
                    .messages
                    .iter()
                    .map(|message| SearchMessage {
                        role: message.role,
                        text: message.text.clone(),
                    })
                    .collect(),
            }
        } else {
            let directory = transcript_directory(store_dir, cwd);
            let reader = BufReader::new(File::open(self.transcript.path(&directory))?);
            serde_json::from_reader(reader)?
        };
        if transcript.id != self.id || transcript.messages.len() != self.message_count {
            return Err(AgentError::Protocol(format!(
                "Archive transcript does not match chat {}",
                self.id
            )));
        }
        Ok(transcript.messages)
    }

    fn pending_chat(&self) -> Result<Option<Arc<StoredChat>>, AgentError> {
        self.pending.as_ref().map_or(Ok(None), |pending| {
            pending
                .lock()
                .map(|chat| chat.clone())
                .map_err(|_| std::io::Error::other("Archive transcript lock is poisoned").into())
        })
    }

    fn release_pending_chat(&self) {
        if let Some(pending) = &self.pending
            && let Ok(mut chat) = pending.lock()
        {
            *chat = None;
        }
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

/// A transcript read for searching; serde skips every other field.
#[derive(Deserialize)]
struct SearchTranscript {
    id: String,
    messages: Vec<SearchMessage>,
}

#[derive(Deserialize)]
struct ArchiveIndex {
    schema_version: u32,
    chats: Vec<Box<RawValue>>,
}

/// Archive index entries, split into the ones this build knows and verbatim foreign ones.
#[derive(Default)]
struct IndexEntries {
    known: Vec<ArchivedChat>,
    /// Entries of providers unknown to this build. Their transcripts are never removed.
    foreign: Vec<Box<RawValue>>,
}

pub(super) fn read_index(path: &Path) -> Result<Option<Vec<ArchivedChat>>, AgentError> {
    Ok(read_index_entries(path)?.map(|entries| entries.known))
}

fn read_index_entries(path: &Path) -> Result<Option<IndexEntries>, AgentError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let index: ArchiveIndex = serde_json::from_reader(BufReader::new(file))?;
    if index.schema_version != INDEX_VERSION {
        return Err(AgentError::UnsupportedSchema {
            found: index.schema_version,
            expected: INDEX_VERSION,
        });
    }
    let mut entries = IndexEntries::default();
    for raw in index.chats {
        match parse_entry(raw)? {
            Entry::Known(chat) => entries.known.push(chat),
            Entry::Foreign(raw) => entries.foreign.push(raw),
        }
    }
    Ok(Some(entries))
}

pub(super) fn write_index(
    store_dir: &Path,
    path: &Path,
    chats: &[ArchivedChat],
    foreign: &[Box<RawValue>],
) -> Result<(), AgentError> {
    #[derive(Serialize)]
    struct BorrowedIndex<'a> {
        schema_version: u32,
        chats: WithForeign<'a, ArchivedChat>,
    }

    write_json_atomic(
        store_dir,
        path,
        &BorrowedIndex {
            schema_version: INDEX_VERSION,
            chats: WithForeign {
                known: chats,
                foreign,
            },
        },
        true,
    )
}

pub(super) fn transcript_directory(store_dir: &Path, cwd: &Path) -> PathBuf {
    WorkspaceChatStore::archive_path_for(store_dir, cwd).with_extension("chats")
}

pub(super) fn stage_legacy_chat(
    directory: &Path,
    chat: &StoredChat,
    from_split_archive: bool,
) -> Result<ArchivedChat, AgentError> {
    let transcript = TranscriptId {
        chat_hash: fnv1a(chat.id.as_bytes()),
        timestamp: chat.updated_at_secs,
        process: 0,
        sequence: u64::from(from_split_archive),
    };
    fs::create_dir_all(directory)?;
    write_json_atomic(directory, &transcript.path(directory), chat, true)?;
    Ok(ArchivedChat::from_chat(chat, transcript))
}

pub(super) fn persist(
    store_dir: &Path,
    cwd: &Path,
    chats: &[ArchivedChat],
    write_active: impl FnOnce() -> Result<(), AgentError>,
) -> Result<(), AgentError> {
    let path = WorkspaceChatStore::archive_path_for(store_dir, cwd);
    let IndexEntries {
        known: previous,
        foreign,
    } = read_index_entries(&path)?.unwrap_or_default();
    let directory = transcript_directory(store_dir, cwd);

    for chat in chats {
        if let Some(pending) = chat.pending_chat()? {
            fs::create_dir_all(&directory)?;
            write_json_atomic(
                &directory,
                &chat.transcript.path(&directory),
                pending.as_ref(),
                true,
            )?;
        }
    }

    // Publish new archives before replacing the active file. Keep removed entries recoverable
    // until the active file is durable, since a removal may be a restore. The loader chooses
    // the newer copy of a chat if interrupted between these writes.
    let mut previous_by_id: HashMap<_, _> = previous
        .iter()
        .cloned()
        .map(|chat| (chat.id.clone(), chat))
        .collect();
    let mut indexed_changes = false;
    for chat in chats {
        if previous_by_id
            .get(&chat.id)
            .is_none_or(|old| !old.same_version(chat))
        {
            indexed_changes = true;
        }
        previous_by_id.insert(chat.id.clone(), chat.clone());
    }
    let has_removals = previous_by_id.len() > chats.len();
    if indexed_changes {
        if has_removals {
            let interim: Vec<_> = previous_by_id.into_values().collect();
            write_index(store_dir, &path, &interim, &foreign)?;
        } else {
            write_index(store_dir, &path, chats, &foreign)?;
        }
    }
    for chat in chats {
        chat.release_pending_chat();
    }
    write_active()?;
    if has_removals {
        write_index(store_dir, &path, chats, &foreign)?;
    }

    let kept: HashSet<_> = chats.iter().map(|chat| chat.transcript).collect();
    for old in previous {
        if !kept.contains(&old.transcript)
            && let Err(err) = fs::remove_file(old.transcript.path(&directory))
            && err.kind() != ErrorKind::NotFound
        {
            warn!(chat_id = %old.id, error = %err, "Failed to remove old archive transcript");
        }
    }
    Ok(())
}
