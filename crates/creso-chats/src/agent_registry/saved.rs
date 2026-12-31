//! What is known about the saved chats of a project.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::chat_files::{ChatFiles, SavedChat};
use creso_agents::{ArchivedChat, LocalSessionId, StoredChat};
use creso_chats_client::store::{StoreError, StoreProblem};
use creso_core::clock::unix_secs;

use super::persistence::LoadedChats;
use super::{AgentRegistry, StoreLoadState, WorkspaceAgentRuntime};
use crate::context::{Cx, ReadCx};
use crate::revision::Revision;

/// Whether saving a chat counts as using it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Used {
    Now,
    /// It keeps its time and its place in the lists.
    Before,
}

/// The saved chats of a project, without what is in them. Changes here are made when they are on
/// their way to the disk.
#[derive(Debug, Default)]
pub struct SavedChats {
    /// When each active chat was used last, in seconds since the Unix epoch.
    active: HashMap<String, u64>,
    /// Newest first.
    archive: Vec<ArchivedChat>,
    archive_revision: Revision,
    last_number: u64,
    load_error: Option<StoreError>,
    /// What loading found.
    found: Vec<StoreProblem>,
    unsaved: BTreeMap<String, StoreError>,
    problems: Arc<[StoreProblem]>,
}

impl AgentRegistry {
    /// The open chats of a project that say something, and when each was used last.
    pub(crate) fn last_used(project: &Path, cx: &ReadCx<'_>) -> Vec<(String, u64)> {
        let registry = cx.try_global::<Self>();
        let runtime = registry.and_then(|registry| registry.workspaces.get(project));
        let Some((runtime, profiles)) = runtime.zip(cx.profiles()) else {
            return Vec::new();
        };
        let chats = runtime.visible_sessions(profiles);
        let chats = chats.filter(|chat| chat.has_persistable_content());
        chats
            .map(|chat| {
                let used = runtime.saved.used_at(&chat.chat_id);
                let used = used.unwrap_or(chat.opened_at_ms / 1000);
                (chat.chat_id.clone(), used)
            })
            .collect()
    }
}

impl SavedChats {
    /// Why the chats could not be loaded.
    #[must_use]
    pub const fn load_error(&self) -> Option<&StoreError> {
        self.load_error.as_ref()
    }

    /// What the user has to hear about.
    #[must_use]
    pub const fn problems(&self) -> &Arc<[StoreProblem]> {
        &self.problems
    }

    /// The archived chats, newest first.
    #[must_use]
    pub fn archived_chats(&self) -> &[ArchivedChat] {
        &self.archive
    }

    /// Changes whenever [`Self::archived_chats`] may have changed.
    #[must_use]
    pub const fn archive_revision(&self) -> Revision {
        self.archive_revision
    }

    #[must_use]
    pub fn archived_chat(&self, chat_id: &str) -> Option<&ArchivedChat> {
        self.archive.iter().find(|chat| chat.id == chat_id)
    }

    /// Whether the active chat `chat_id` is saved.
    #[must_use]
    pub fn has(&self, chat_id: &str) -> bool {
        self.active.contains_key(chat_id)
    }

    /// When the active chat `chat_id` was used last, if it is saved.
    #[must_use]
    pub fn used_at(&self, chat_id: &str) -> Option<u64> {
        self.active.get(chat_id).copied()
    }

    /// Takes over what was loaded, except for the active chats themselves.
    pub(super) fn take_loaded(&mut self, chats: &[SavedChat], loaded: LoadedChats) {
        self.active = chats
            .iter()
            .map(|saved| (saved.chat.id.clone(), saved.chat.updated_at_secs))
            .collect();
        self.archive = loaded.archive;
        self.archive_revision = Revision::next();
        self.last_number = self.last_number.max(loaded.last_number);
        self.load_error = loaded.error;
        self.unsaved.extend(loaded.unsaved);
        // Taking over and loading both look at the same files.
        self.found.clear();
        for problem in loaded.problems {
            if !self.found.contains(&problem) {
                self.found.push(problem);
            }
        }
        self.collect_problems();
    }

    /// Notes how saving `chat_id` ended. Returns whether the problems changed.
    pub(super) fn note_written(&mut self, chat_id: &str, result: Result<(), StoreError>) -> bool {
        let changed = match result {
            Ok(()) => self.unsaved.remove(chat_id).is_some(),
            Err(error) => self.unsaved.insert(chat_id.to_owned(), error.clone()) != Some(error),
        };
        if changed {
            self.collect_problems();
        }
        changed
    }

    fn collect_problems(&mut self) {
        let unsaved = self.unsaved.iter().map(|(chat, error)| {
            let (chat, error) = (chat.clone(), error.clone());
            StoreProblem::NotSaved { chat, error }
        });
        self.problems = unsaved.chain(self.found.iter().cloned()).collect();
    }

    /// Gives `chat` its time and notes it as saved.
    pub(super) fn note_active(&mut self, chat: &mut StoredChat, used: Used) {
        chat.updated_at_secs = self.time(&chat.id, used);
        self.active.insert(chat.id.clone(), chat.updated_at_secs);
        self.leave_archive(&chat.id);
    }

    /// Gives `chat` its time and puts it into the archive.
    pub(super) fn note_archived(
        &mut self,
        chat: &mut StoredChat,
        copy_of: Option<String>,
        file: PathBuf,
    ) {
        chat.updated_at_secs = self.time(&chat.id, Used::Now);
        self.active.remove(&chat.id);
        self.archive.retain(|other| other.id != chat.id);
        self.archive.push(ArchivedChat::new(chat, copy_of, file));
        self.archive
            .sort_by_key(|chat| std::cmp::Reverse(chat.updated_at_secs));
        self.archive_revision = Revision::next();
    }

    /// Puts an imported chat into the archive while preserving its original timestamp.
    pub(super) fn note_imported(&mut self, chats: Vec<ArchivedChat>) {
        let ids: std::collections::HashSet<_> = chats.iter().map(|c| &c.id).collect();
        self.archive.retain(|other| !ids.contains(&other.id));
        self.archive.extend(chats);
        self.archive
            .sort_by_key(|chat| std::cmp::Reverse(chat.updated_at_secs));
        self.archive_revision = Revision::next();
    }

    /// Takes `chat_id` out of the archive. Returns whether it was there.
    pub fn leave_archive(&mut self, chat_id: &str) -> bool {
        let before = self.archive.len();
        // Asked first: most chats are not in the archive, and nothing changes then.
        if self.archived_chat(chat_id).is_some() {
            self.archive.retain(|chat| chat.id != chat_id);
            self.archive_revision = Revision::next();
        }
        self.archive.len() != before
    }

    #[cfg(test)]
    pub(super) fn note_loaded_for_test(&mut self, chat: &StoredChat) {
        self.active.insert(chat.id.clone(), chat.updated_at_secs);
    }

    fn time(&self, chat_id: &str, used: Used) -> u64 {
        let before = self.used_at(chat_id).unwrap_or_default();
        match used {
            Used::Before if before > 0 => before,
            Used::Now | Used::Before => unix_secs().max(before),
        }
    }

    const fn next_number(&mut self) -> u64 {
        self.last_number = self.last_number.saturating_add(1);
        self.last_number
    }
}

impl WorkspaceAgentRuntime {
    /// Whether changes of the chats can be saved: they are loaded, so nothing is written over that
    /// nobody has seen.
    pub(super) const fn can_save(&self) -> bool {
        matches!(self.load_state, StoreLoadState::Loaded) && self.saved.load_error().is_none()
    }

    /// Makes the copy of a chat to save, with the messages the agent has. `None` when it has
    /// nothing worth saving.
    pub(super) fn take_save(
        &mut self,
        local_id: LocalSessionId,
        used: Used,
    ) -> Option<(StoredChat, Vec<u64>)> {
        let index = self.sessions.iter().position(|s| s.local_id == local_id)?;
        let session = self.sessions.get_mut(index)?;
        // A chat is saved once it has content, and stays up to date after that, so that emptying
        // its queue is saved too.
        if session.ephemeral
            || !(session.has_persistable_content() || self.saved.has(&session.chat_id))
        {
            return None;
        }
        let settled = session.take_settled();
        let session = self.sessions.get(index)?;
        let mut chat = self.to_stored(session);
        self.saved.note_active(&mut chat, used);
        Some((chat, settled))
    }

    /// Makes the copy of a chat to save it in the archive of the chat folder `dir`.
    pub(super) fn take_archive(
        &mut self,
        local_id: LocalSessionId,
        dir: &Path,
    ) -> Option<(StoredChat, Vec<u64>)> {
        let saved = &mut self.saved;
        let mut sessions = self.sessions.iter_mut();
        let session = sessions.find(|session| session.local_id == local_id)?;
        if session.ephemeral {
            return None;
        }
        // Nothing is sent any more once the chat is closed.
        session.give_up_sending();
        let mut chat = session.to_stored_chat(true);
        if !chat.has_content() && !saved.has(&chat.id) {
            return None;
        }
        let file = ChatFiles::file_of(dir, &self.root_path, &chat.id);
        saved.note_archived(&mut chat, session.copy_of.clone(), file);
        Some((chat, session.take_settled()))
    }
}

impl AgentRegistry {
    /// The title for a new chat (`#1`, `#2`, …). No number comes twice.
    pub(super) fn next_chat_title(&mut self, canonical_cwd: &Path, cx: &ReadCx<'_>) -> String {
        let runtime = self.ensure_workspace_mut(canonical_cwd, false);
        let number = runtime.saved.next_number();
        if runtime.can_save() {
            self.persistence.note_number(canonical_cwd, number, cx);
        }
        format!("#{number}")
    }

    /// Gives the chats among `chats` that were started before the others were loaded a number no
    /// other chat has. The user's and the agent's titles stay.
    pub(super) fn number_open_chats(
        &mut self,
        canonical_cwd: &Path,
        chats: &[LocalSessionId],
        cx: &ReadCx<'_>,
    ) {
        for id in chats {
            let session = self.workspaces.get(canonical_cwd);
            let session = session.and_then(|runtime| {
                let session = runtime.session(*id)?;
                Some(session.title.starts_with('#') && !runtime.saved.has(&session.chat_id))
            });
            if session != Some(true) {
                continue;
            }
            let title = self.next_chat_title(canonical_cwd, cx);
            let runtime = self.workspaces.get_mut(canonical_cwd);
            if let Some(session) = runtime.and_then(|runtime| runtime.session_mut(*id)) {
                session.title = title;
            }
        }
    }

    /// Saves a chat in the background, if its project is loaded.
    pub(super) fn save_chat(
        &mut self,
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        used: Used,
        cx: &ReadCx<'_>,
    ) {
        let Some(runtime) = self.workspaces.get_mut(canonical_cwd) else {
            return;
        };
        if !runtime.can_save() {
            return;
        }
        if let Some((chat, settled)) = runtime.take_save(local_id, used) {
            self.persistence.save(canonical_cwd, chat, settled, cx);
        }
    }

    /// Saves every chat of a project as it is.
    pub(super) fn save_all(&mut self, canonical_cwd: &Path, cx: &ReadCx<'_>) {
        let Some(runtime) = self.workspaces.get(canonical_cwd) else {
            return;
        };
        let chats: Vec<_> = runtime.sessions.iter().map(|chat| chat.local_id).collect();
        for chat in chats {
            self.save_chat(canonical_cwd, chat, Used::Before, cx);
        }
    }

    /// Takes note of how saving went, and tries again later what is not saved.
    pub(super) fn chats_written(cx: &mut Cx<'_>) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        let written = registry.persistence.take_written();
        registry.persistence.plan_retry(cx);
        // Saving is no change by itself: only write the state when somebody can see one.
        let news = written.iter().any(|written| {
            let runtime = registry.workspaces.get(&written.project);
            runtime.is_some_and(|runtime| {
                written.result.is_err() || runtime.saved.unsaved.contains_key(&written.chat_id)
            })
        });
        if !news {
            return;
        }
        cx.update_global::<Self, _>(|registry, _| {
            for written in written {
                if let Some(runtime) = registry.workspaces.get_mut(&written.project) {
                    runtime.saved.note_written(&written.chat_id, written.result);
                }
            }
        });
    }

    /// Loads the chats of a project that could not be loaded, and saves the ones that are not
    /// saved.
    pub(crate) fn retry_store(canonical_cwd: &Path, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let load = cx.update_global::<Self, _>(|registry, cx| {
            registry.persistence.retry(cx);
            let runtime = registry.workspaces.get_mut(canonical_cwd)?;
            runtime.saved.load_error.as_ref()?;
            runtime.load_state = StoreLoadState::Unloaded;
            Some(())
        });
        if load.is_some() {
            Self::load_workspace_store_async(canonical_cwd.to_path_buf(), cx);
        }
    }
}
