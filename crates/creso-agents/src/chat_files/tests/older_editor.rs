//! Writes the old folder like CresoEdit 4.6.0, so that tests can let an older editor go on. What
//! 4.6.0 itself wrote is in `fixtures/old`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use creso_core::clock::unix_secs;
use serde::{Deserialize, Serialize};

use super::*;

static NEXT_TRANSCRIPT: AtomicU64 = AtomicU64::new(1);

/// Name of a transcript, as the index has it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Transcript {
    chat_hash: u64,
    timestamp: u64,
    process: u32,
    sequence: u64,
}

impl Transcript {
    fn next() -> Self {
        Self {
            chat_hash: 1,
            timestamp: unix_secs(),
            process: std::process::id(),
            sequence: NEXT_TRANSCRIPT.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn path(self, dir: &Path) -> PathBuf {
        dir.join(format!(
            "{:016x}-{:016x}-{:08x}-{:016x}.json",
            self.chat_hash, self.timestamp, self.process, self.sequence
        ))
    }
}

/// An entry of the index. Its title and time count, not those of the transcript.
#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    provider: ProviderId,
    profile_label: String,
    title: String,
    title_locked: bool,
    model_id: Option<String>,
    message_count: usize,
    updated_at_secs: u64,
    transcript: Transcript,
}

#[derive(Serialize, Deserialize)]
struct List<T> {
    schema_version: u32,
    #[serde(default)]
    last_chat_number: u64,
    chats: Vec<T>,
}

/// The chats of one project in an older editor.
#[derive(Default)]
pub(super) struct OlderEditor {
    /// Newest first.
    pub(super) chats: Vec<StoredChat>,
    /// Newest first, each with its transcript.
    archive: Vec<(Entry, StoredChat)>,
    pub(super) last_chat_number: u64,
}

impl OlderEditor {
    pub(super) fn active_path(dir: &Path, project: &Path) -> PathBuf {
        dir.join(format!("{}.json", project_key(project)))
    }

    pub(super) fn index_path(dir: &Path, project: &Path) -> PathBuf {
        dir.join(format!("{}.archive-index.json", project_key(project)))
    }

    pub(super) fn load(dir: &Path, project: &Path) -> TestResult<Self> {
        let mut editor = Self::default();
        let active = Self::active_path(dir, project);
        if active.exists() {
            let list: List<StoredChat> = serde_json::from_slice(&fs::read(active)?)?;
            editor.chats = list.chats;
            editor.last_chat_number = list.last_chat_number;
        }
        let index = Self::index_path(dir, project);
        if index.exists() {
            let list: List<Entry> = serde_json::from_slice(&fs::read(&index)?)?;
            for entry in list.chats {
                let transcript = entry.transcript.path(&index.with_extension("chats"));
                let chat = serde_json::from_slice(&fs::read(transcript)?)?;
                editor.archive.push((entry, chat));
            }
        }
        Ok(editor)
    }

    pub(super) fn save(&self, dir: &Path, project: &Path) -> TestResult {
        fs::create_dir_all(dir)?;
        let index = Self::index_path(dir, project);
        let transcripts = index.with_extension("chats");
        for (entry, chat) in &self.archive {
            let path = entry.transcript.path(&transcripts);
            if !path.exists() {
                fs::create_dir_all(&transcripts)?;
                fs::write(path, serde_json::to_vec(chat)?)?;
            }
        }
        if index.exists() || !self.archive.is_empty() {
            let list = List {
                schema_version: 1,
                last_chat_number: 0,
                chats: self.archive.iter().map(|(entry, _)| entry).collect(),
            };
            fs::write(&index, serde_json::to_vec(&list)?)?;
        }
        let list = List {
            schema_version: 1,
            last_chat_number: self.last_chat_number,
            chats: self.chats.iter().collect(),
        };
        fs::write(Self::active_path(dir, project), serde_json::to_vec(&list)?)?;
        if transcripts.exists() {
            let kept: HashSet<_> = self
                .archive
                .iter()
                .map(|(entry, _)| entry.transcript.path(&transcripts))
                .collect();
            for file in fs::read_dir(&transcripts)? {
                let path = file?.path();
                if !kept.contains(&path) {
                    fs::remove_file(path)?;
                }
            }
        }
        Ok(())
    }

    /// Saves a chat that was just changed. An archived one is restored.
    pub(super) fn upsert(&mut self, mut chat: StoredChat) {
        let now = unix_secs();
        let archived = self.archive.iter().position(|(e, _)| e.id == chat.id);
        if let Some((entry, _)) = archived.map(|index| self.archive.remove(index)) {
            chat.updated_at_secs = now.max(entry.updated_at_secs + 1);
            self.chats.push(chat);
        } else if let Some(saved) = self.chats.iter_mut().find(|saved| saved.id == chat.id) {
            chat.updated_at_secs = now.max(saved.updated_at_secs);
            *saved = chat;
        } else {
            chat.updated_at_secs = now;
            self.chats.push(chat);
        }
        self.sort();
    }

    /// Whether there was such a chat to archive.
    pub(super) fn archive(&mut self, id: &str) -> bool {
        let Some(index) = self.chats.iter().position(|chat| chat.id == id) else {
            return self.archive.iter().any(|(entry, _)| entry.id == id);
        };
        let mut chat = self.chats.remove(index);
        chat.archived = true;
        chat.updated_at_secs = unix_secs().max(chat.updated_at_secs);
        let entry = Entry {
            id: chat.id.clone(),
            provider: chat.provider,
            profile_label: chat.profile_label.clone(),
            title: chat.title.clone(),
            title_locked: chat.title_locked,
            model_id: chat.model_id.clone(),
            message_count: chat.messages.len(),
            updated_at_secs: chat.updated_at_secs,
            transcript: Transcript::next(),
        };
        self.archive.push((entry, chat));
        self.sort();
        true
    }

    /// Renames an archived chat, which changes only the index.
    pub(super) fn rename_archived(&mut self, id: &str, title: &str) -> TestResult {
        let mut entries = self.archive.iter_mut().map(|(entry, _)| entry);
        let entry = entries.find(|entry| entry.id == id).ok_or("not archived")?;
        title.clone_into(&mut entry.title);
        entry.title_locked = true;
        Ok(())
    }

    pub(super) fn delete(&mut self, id: &str) {
        self.chats.retain(|chat| chat.id != id);
        self.archive.retain(|(entry, _)| entry.id != id);
    }

    /// An archived chat as the older editor shows it.
    pub(super) fn archived_chat(&self, id: &str) -> Option<StoredChat> {
        let (entry, chat) = self.archive.iter().find(|(entry, _)| entry.id == id)?;
        let mut chat = chat.clone();
        chat.title.clone_from(&entry.title);
        chat.title_locked = entry.title_locked;
        chat.updated_at_secs = entry.updated_at_secs;
        Some(chat)
    }

    fn sort(&mut self) {
        self.chats
            .sort_by_key(|chat| std::cmp::Reverse(chat.updated_at_secs));
        self.archive
            .sort_by_key(|(entry, _)| std::cmp::Reverse(entry.updated_at_secs));
    }
}
