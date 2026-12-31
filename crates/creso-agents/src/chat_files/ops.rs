//! Saving, loading, listing, and deleting chats.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use creso_core::clock::unix_secs;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::disk;
use super::error::{At as _, ChatFileProblem, ChatFilesError, ProblemKind};
use super::file::{self, Body, Header, Previous, Unread};
use super::shape::Shape;
use super::{CHAT_FILES_FORMAT, ChatFiles, chat_file_name, is_chat_file_name, project_key};
use crate::stored_chat::parse_hash_title;
use crate::{ExternalTool, ProviderId, StoredChat, clamp_chat_title};

/// A chat with what the store knows about it.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedChat {
    /// The chat as it was saved. While the queue is paused, `queue.resume` is off.
    pub chat: StoredChat,
    /// Messages that were about to go to the agent when the program ended. Nobody knows whether
    /// they arrived: show them as such and let the user decide, never send them again by itself.
    pub being_sent: Vec<u64>,
    /// Queued and planned messages wait for [`ChatFiles::resume_queue`]: an older editor could
    /// send them as well.
    pub queue_paused: bool,
    /// Set when this chat went on in an older editor while the chat named here went on in this
    /// store. The user has to see why there are two.
    pub copy_of: Option<String>,
}

/// What a list shows of a chat, read without its messages.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of a chat, not a packed mode enum"
)]
pub struct ChatSummary {
    /// Stable identifier, unique within the project.
    pub id: String,
    /// Provider the chat belongs to.
    pub provider: ProviderId,
    /// Account profile, when it is not the default one.
    pub profile_id: Option<String>,
    /// Name of the account profile.
    pub profile_label: String,
    /// Model last used.
    pub model_id: Option<String>,
    /// Title.
    pub title: String,
    /// Whether the user chose the title.
    pub title_locked: bool,
    /// Whether the user marked it to come back to it.
    pub marked: bool,
    /// Whether it is in the archive.
    pub archived: bool,
    /// Number of messages.
    pub message_count: usize,
    /// Number of messages waiting in the queue.
    pub queued: usize,
    /// Number of messages planned for later.
    pub scheduled: usize,
    /// See [`SavedChat::queue_paused`].
    pub queue_paused: bool,
    /// See [`SavedChat::being_sent`].
    pub being_sent: Vec<u64>,
    /// See [`SavedChat::copy_of`].
    pub copy_of: Option<String>,
    /// External tool this chat was imported from, if any.
    pub imported_from: Option<ExternalTool>,
    /// Last change in seconds since the Unix epoch.
    pub updated_at_secs: u64,
    /// When it was opened, in milliseconds since the Unix epoch; 0 when it is not known.
    pub opened_at_ms: u64,
    /// The file it is saved in.
    pub file: PathBuf,
}

/// A chat of a provider this version does not know. It stays as it is until an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownProviderChat {
    /// Identifier of the chat.
    pub id: String,
    /// The provider as saved.
    pub provider: String,
}

/// The chats of one project, active and archived.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectChats {
    /// Last changed first.
    pub chats: Vec<ChatSummary>,
    /// Chats that need an update to be shown.
    pub unknown_provider: Vec<UnknownProviderChat>,
}

/// What saving does to the note that a message is being sent.
#[derive(Clone, Copy)]
enum Delivery {
    Unchanged,
    Starts(u64),
    Arrived(u64),
}

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format: u32,
    last_chat_number: u64,
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl ChatFiles {
    /// Saves `chat`, and nothing else. When this returns, it is on disk. Fields of newer versions
    /// in the saved chat stay. The notes about messages being sent and about a paused queue stay as
    /// well, as long as those messages are there.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]; the version saved before is still there then.
    pub fn save(&mut self, project: &Path, chat: &StoredChat) -> Result<(), ChatFilesError> {
        self.save_with(project, chat, Delivery::Unchanged)
    }

    /// Saves `chat` with the note that its message `message_id` is being sent. Send it only after
    /// this has succeeded, and call [`Self::save_sent`] when the agent has it.
    ///
    /// `chat.queue` must no longer have the message, or it would be sent from there again.
    ///
    /// # Errors
    ///
    /// As [`Self::save`], and [`ChatFilesError::MissingMessage`].
    pub fn save_before_sending(
        &mut self,
        project: &Path,
        chat: &StoredChat,
        message_id: u64,
    ) -> Result<(), ChatFilesError> {
        if !chat.messages.iter().any(|message| message.id == message_id) {
            return Err(ChatFilesError::MissingMessage {
                chat_id: chat.id.clone(),
                message_id,
            });
        }
        self.save_with(project, chat, Delivery::Starts(message_id))
    }

    /// Saves `chat` and removes the note that `message_id` is being sent, because the agent has it
    /// or the user has decided what to do with it.
    ///
    /// # Errors
    ///
    /// As [`Self::save`].
    pub fn save_sent(
        &mut self,
        project: &Path,
        chat: &StoredChat,
        message_id: u64,
    ) -> Result<(), ChatFilesError> {
        self.save_with(project, chat, Delivery::Arrived(message_id))
    }

    fn save_with(
        &mut self,
        project: &Path,
        chat: &StoredChat,
        delivery: Delivery,
    ) -> Result<(), ChatFilesError> {
        let path = self.chat_path(project, &chat.id);
        if self.deleted.contains(&path) {
            return Err(ChatFilesError::Missing(chat.id.clone()));
        }
        let mut details = file::details_of(chat)?;
        details.insert(String::from("title"), clamp_chat_title(&chat.title).into());
        let mut body = file::body_of(&chat.messages, &chat.queue)?;
        let saved = match file::read_header(&path) {
            Ok(header) => Some(header),
            Err(Unread::Missing) => None,
            Err(Unread::Damaged(reason)) => {
                self.set_aside(&path, Some(&chat.id), &reason)?;
                None
            }
            Err(other) => return Err(self.unread(&path, &chat.id, other)),
        };
        if let Some(old) = &saved
            && ["remote_session_id", "previous_remote_session_id"]
                .iter()
                .any(|key| old.chat.get(*key) != details.get(*key))
        {
            self.remember_header(&old.chat)?;
        }
        if saved.as_ref().is_some_and(|saved| saved.deleted) {
            return Err(ChatFilesError::Missing(chat.id.clone()));
        }
        let mut plain = true;
        if let Some(saved) = &saved
            && !self.plain.contains(&path)
        {
            if let Some(provider) = file::unknown_provider(&saved.chat) {
                return Err(unknown_provider(&chat.id, provider));
            }
            let previous = match file::read_parts(&path) {
                Ok((_, body)) => Previous::new(saved.chat.clone(), &body).map_err(Unread::from),
                Err(err) => Err(err),
            };
            match previous {
                Ok(previous) if previous.is_plain() => {}
                Ok(previous) => {
                    previous.carry_into(&mut details, &mut body)?;
                    plain = false;
                }
                Err(Unread::Damaged(reason)) => {
                    self.set_aside(&path, Some(&chat.id), &reason)?;
                }
                Err(other) => return Err(self.unread(&path, &chat.id, other)),
            }
        }
        let mut header = saved.unwrap_or_default();
        header.format = CHAT_FILES_FORMAT;
        header.id.clone_from(&chat.id);
        if let Some(origin) = &mut header.origin {
            origin.saved = true;
        }
        header.chat = details;
        header.queue_paused &= !chat.queue.is_empty();
        let messages: HashSet<u64> = chat.messages.iter().map(|message| message.id).collect();
        header.being_sent.retain(|id| messages.contains(id));
        match delivery {
            Delivery::Unchanged => {}
            Delivery::Starts(id) if header.being_sent.contains(&id) => {}
            Delivery::Starts(id) => header.being_sent.push(id),
            Delivery::Arrived(id) => header.being_sent.retain(|sent| *sent != id),
        }
        header.describe(&Shape::of(&body));
        self.write_chat(&path, &header, &body)?;
        if plain {
            self.plain.insert(path);
        }
        Ok(())
    }

    /// Reads a chat with its messages, exactly as it was saved.
    ///
    /// # Errors
    ///
    /// [`ChatFilesError::Missing`], [`ChatFilesError::UnknownProvider`],
    /// [`ChatFilesError::UpdateNeeded`], and [`ChatFilesError::Damaged`] when the file cannot be
    /// read: it is set aside then.
    pub fn load(&mut self, project: &Path, chat_id: &str) -> Result<SavedChat, ChatFilesError> {
        let path = self.chat_path(project, chat_id);
        let (header, body) =
            file::read_parts(&path).map_err(|err| self.unread(&path, chat_id, err))?;
        if header.deleted {
            return Err(ChatFilesError::Missing(chat_id.to_owned()));
        }
        if let Some(provider) = file::unknown_provider(&header.chat) {
            return Err(unknown_provider(chat_id, provider));
        }
        let parsed = file::parse_details(&header.chat)
            .and_then(|chat| Ok((chat, serde_json::from_str::<Body>(&body)?)));
        let (mut chat, body) =
            parsed.map_err(|err| self.unread(&path, chat_id, Unread::from(err)))?;
        chat.messages = body.messages;
        chat.queue = body.queue;
        chat.queue.resume &= !header.queue_paused;
        Ok(SavedChat {
            chat,
            being_sent: header.being_sent,
            queue_paused: header.queue_paused,
            copy_of: header.copy_of,
        })
    }

    /// Lists the chats of a project without reading their messages. Files that cannot be read are
    /// in [`Self::take_problems`] afterwards; they do not affect the others.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder cannot be read.
    pub fn list(&mut self, project: &Path) -> Result<ProjectChats, ChatFilesError> {
        let headers = self.headers(&self.project_dir(project))?;
        let mut list = ProjectChats::default();
        let mut chats = Vec::new();
        for (path, header) in headers {
            if header.deleted {
                continue;
            }
            if let Some(provider) = file::unknown_provider(&header.chat) {
                list.unknown_provider.push(UnknownProviderChat {
                    id: header.id.clone(),
                    provider: provider.to_owned(),
                });
                continue;
            }
            let position = header.origin.as_ref().map_or(0, |origin| origin.position);
            match file::parse_details(&header.chat) {
                Ok(chat) => chats.push((position, summary(path, header, chat))),
                Err(err) => self.set_aside_or_note(&path, Some(&header.id), &err.to_string()),
            }
        }
        chats.sort_by(|(a_place, a), (b_place, b)| {
            let key = |place: &usize, chat: &ChatSummary| {
                (
                    Reverse(chat.updated_at_secs),
                    *place,
                    Reverse(chat.opened_at_ms),
                )
            };
            key(a_place, a)
                .cmp(&key(b_place, b))
                .then_with(|| a.id.cmp(&b.id))
        });
        list.chats = chats.into_iter().map(|(_, chat)| chat).collect();
        list.unknown_provider.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(list)
    }

    /// The first lines of all chat files in the project folder `dir`, also of deleted chats.
    /// Damaged files are set aside.
    pub(super) fn headers(&mut self, dir: &Path) -> Result<Vec<(PathBuf, Header)>, ChatFilesError> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err).at(dir),
        };
        let mut headers = Vec::new();
        for entry in entries {
            let entry = entry.at(dir)?;
            if !is_chat_file_name(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let path = entry.path();
            let (kind, detail) = match file::read_header(&path) {
                Ok(header) => {
                    headers.push((path, header));
                    continue;
                }
                Err(Unread::Missing) => continue,
                Err(Unread::Damaged(reason)) => {
                    self.set_aside_or_note(&path, None, &reason);
                    continue;
                }
                Err(Unread::Newer(found)) => (ProblemKind::Newer, format!("format {found}")),
                Err(Unread::Io(err)) => (ProblemKind::Unreadable, err.to_string()),
            };
            self.problems.push(ChatFileProblem {
                path,
                chat_id: None,
                kind,
                detail,
            });
        }
        Ok(headers)
    }

    /// Deletes a chat for good, so that a late [`Self::save`] of it fails with
    /// [`ChatFilesError::Missing`]. Returns whether it was there. A chat that was taken over does not
    /// come back when an older editor changes it.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]; the chat is still there then.
    pub fn delete(&mut self, project: &Path, chat_id: &str) -> Result<bool, ChatFilesError> {
        let path = self.chat_path(project, chat_id);
        let header = match file::read_header(&path) {
            Ok(header) => header,
            Err(Unread::Missing) => return Ok(false),
            Err(err) => return Err(self.unread(&path, chat_id, err)),
        };
        if header.deleted {
            return Ok(false);
        }
        self.remember_header(&header.chat)?;
        if header.origin.is_some() {
            self.write_chat(&path, &header.tombstone(), "")?;
        } else {
            disk::remove_file(&path).at(&path)?;
            let folder = creso_core::sharing::parent_dir(&path);
            disk::sync_dir(folder).at(folder)?;
        }
        self.plain.remove(&path);
        self.deleted.insert(path);
        Ok(true)
    }

    /// Renames a chat, so that titles of the provider no longer replace the user's.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]; nothing has changed then.
    pub fn rename(
        &mut self,
        project: &Path,
        chat_id: &str,
        title: &str,
    ) -> Result<(), ChatFilesError> {
        self.edit(project, chat_id, |header| {
            header.set("title", clamp_chat_title(title).into());
            header.set("title_locked", true.into());
            header.touch();
        })
    }

    /// Moves a chat to the archive or back.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]; nothing has changed then.
    pub fn set_archived(
        &mut self,
        project: &Path,
        chat_id: &str,
        archived: bool,
    ) -> Result<(), ChatFilesError> {
        self.edit(project, chat_id, |header| {
            header.set("archived", archived.into());
            header.touch();
        })
    }

    /// Sets or clears the mark of a chat and keeps its place in the list.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]; nothing has changed then.
    pub fn set_marked(
        &mut self,
        project: &Path,
        chat_id: &str,
        marked: bool,
    ) -> Result<(), ChatFilesError> {
        self.edit(project, chat_id, |header| {
            header.set("marked", marked.into());
        })
    }

    /// Lets the queued and planned messages of a chat that was taken over be sent again.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]; nothing has changed then.
    pub fn resume_queue(&mut self, project: &Path, chat_id: &str) -> Result<(), ChatFilesError> {
        self.edit(project, chat_id, |header| header.queue_paused = false)
    }

    /// Changes the first line of a chat file and copies the messages as they are.
    fn edit(
        &mut self,
        project: &Path,
        chat_id: &str,
        change: impl FnOnce(&mut Header),
    ) -> Result<(), ChatFilesError> {
        let path = self.chat_path(project, chat_id);
        let (mut header, body) =
            file::read_parts(&path).map_err(|err| self.unread(&path, chat_id, err))?;
        if header.deleted {
            return Err(ChatFilesError::Missing(chat_id.to_owned()));
        }
        change(&mut header);
        self.write_chat(&path, &header, &body)
    }

    /// Takes the next number for a new chat's title (`#1`, `#2`, …). No number comes twice, even
    /// when the chat is deleted or never saved.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]; the number is not taken then.
    pub fn next_chat_title(&mut self, project: &Path) -> Result<String, ChatFilesError> {
        let dir = self.project_dir(project);
        let used = self.highest_number_in_titles(&dir)?;
        let number = self.raise_chat_number(&dir, |last| last.max(used).saturating_add(1))?;
        Ok(format!("#{number}"))
    }

    /// The last number used in a chat's title, for a program that counts on by itself and saves its
    /// count with [`Self::note_chat_number`].
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`].
    pub fn last_chat_number(&mut self, project: &Path) -> Result<u64, ChatFilesError> {
        let dir = self.project_dir(project);
        let used = self.highest_number_in_titles(&dir)?;
        self.raise_chat_number(&dir, |last| last.max(used))
    }

    /// Notes that `number` was used in a chat's title.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`].
    pub fn note_chat_number(&mut self, project: &Path, number: u64) -> Result<(), ChatFilesError> {
        let dir = self.project_dir(project);
        self.raise_chat_number(&dir, |last| last.max(number))
            .map(|_| ())
    }

    fn highest_number_in_titles(&mut self, dir: &Path) -> Result<u64, ChatFilesError> {
        let headers = self.headers(dir)?;
        Ok(headers
            .iter()
            .filter_map(|(_, header)| header.chat.get("title")?.as_str())
            .filter_map(parse_hash_title)
            .max()
            .unwrap_or_default())
    }

    /// Replaces the last number used in the project folder `dir`, and returns the new one.
    pub(super) fn raise_chat_number(
        &mut self,
        dir: &Path,
        next: impl FnOnce(u64) -> u64,
    ) -> Result<u64, ChatFilesError> {
        let path = dir.join("project.json");
        let saved = match disk::read_optional(&path).at(&path)? {
            None => None,
            Some(bytes) => match serde_json::from_slice::<ProjectFile>(&bytes) {
                Ok(file) if file.format > CHAT_FILES_FORMAT => {
                    return Err(ChatFilesError::UpdateNeeded { found: file.format });
                }
                Ok(file) => Some(file),
                Err(err) => {
                    self.set_aside(&path, None, &err.to_string())?;
                    None
                }
            },
        };
        let mut file = saved.unwrap_or_else(|| ProjectFile {
            format: CHAT_FILES_FORMAT,
            last_chat_number: 0,
            other: Map::new(),
        });
        let number = next(file.last_chat_number);
        if number > file.last_chat_number {
            file.last_chat_number = number;
            self.write_json(&path, &file)?;
        }
        Ok(number)
    }

    pub(super) fn chat_path(&self, project: &Path, chat_id: &str) -> PathBuf {
        Self::file_of(&self.dir, project, chat_id)
    }

    /// The file of a chat in the chat folder `dir`.
    #[must_use]
    pub fn file_of(dir: &Path, project: &Path, chat_id: &str) -> PathBuf {
        dir.join("projects")
            .join(project_key(project))
            .join(chat_file_name(chat_id))
    }

    /// The error for a chat file that could not be read, which is set aside when it is damaged.
    pub(super) fn unread(&mut self, path: &Path, chat_id: &str, why: Unread) -> ChatFilesError {
        match why {
            Unread::Missing => ChatFilesError::Missing(chat_id.to_owned()),
            Unread::Newer(found) => ChatFilesError::UpdateNeeded { found },
            Unread::Damaged(reason) => self
                .set_aside(path, Some(chat_id), &reason)
                .map_or_else(|err| err, ChatFilesError::Damaged),
            Unread::Io(source) => ChatFilesError::Io {
                path: path.to_path_buf(),
                source,
            },
        }
    }
}

impl Header {
    /// What stays of a chat that is gone, so that it is not taken over again.
    pub(super) fn tombstone(self) -> Self {
        Self {
            format: CHAT_FILES_FORMAT,
            id: self.id,
            deleted: true,
            origin: self.origin,
            ..Self::default()
        }
    }

    fn set(&mut self, key: &str, value: Value) {
        self.chat.insert(key.to_owned(), value);
    }

    /// The chat was used now.
    fn touch(&mut self) {
        let before = self.chat.get("updated_at_secs").and_then(Value::as_u64);
        self.set(
            "updated_at_secs",
            unix_secs().max(before.unwrap_or_default()).into(),
        );
    }
}

fn unknown_provider(chat_id: &str, provider: &str) -> ChatFilesError {
    ChatFilesError::UnknownProvider {
        chat_id: chat_id.to_owned(),
        provider: provider.to_owned(),
    }
}

fn summary(file: PathBuf, header: Header, chat: StoredChat) -> ChatSummary {
    ChatSummary {
        id: header.id,
        provider: chat.provider,
        profile_id: chat.profile_id,
        profile_label: chat.profile_label,
        model_id: chat.model_id,
        title: chat.title,
        title_locked: chat.title_locked,
        marked: chat.marked,
        archived: chat.archived,
        message_count: header.messages,
        queued: header.queued,
        scheduled: header.scheduled,
        queue_paused: header.queue_paused,
        being_sent: header.being_sent,
        copy_of: header.copy_of,
        imported_from: chat.imported_from.map(|origin| origin.tool),
        updated_at_secs: chat.updated_at_secs,
        opened_at_ms: chat.opened_at_ms,
        file,
    }
}
