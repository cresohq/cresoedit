//! GPUI-independent per-workspace agent runtime state.
//!
//! Each canonical workspace path owns at most one [`WorkspaceAgentRuntime`] inside the global
//! [`super::AgentRegistry`], acting as the single source of truth for both open desktop windows
//! and headless Remote Companion sessions.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::chat_files::SavedChat;
use creso_agents::{
    AgentCommand, AgentProfilesConfig, ArchivedChat, LocalSessionId, ProviderId, StoredChat,
    WAKEUP_GRACE,
};
use creso_core::canonicalize_project_path;
use creso_remote::{ArchivedChatSnapshot, GitOverviewDto, workspace_id_for_path};

use super::persistence::LoadedChats;
use super::saved::SavedChats;
use crate::agent_panel::AgentSessionState;
pub use creso_chats_client::project::{StatusCounts, StoreLoadState};

/// Single source of truth for all agent chats and headless state belonging to one workspace root.
pub struct WorkspaceAgentRuntime {
    pub workspace_id: String,
    pub root_path: PathBuf,
    pub saved: SavedChats,
    pub load_state: StoreLoadState,
    pub sessions: Vec<AgentSessionState>,
    pub restoring_chats: HashSet<String>,
    pub chat_seq: u64,
    /// Open `WindowId::as_u64()` values currently viewing this workspace.
    pub attached_windows: HashSet<u64>,
    /// The windows whose overview lists the chats of this workspace. They keep it loaded, but do
    /// not count as showing it.
    pub listed_by: HashSet<u64>,
    /// Whether this workspace is pinned in `config.remote.pinned_projects`.
    pub pinned_for_remote: bool,
    /// Cached lightweight Git overview for headless Remote Companion access.
    pub git_cache: Option<GitOverviewDto>,
    /// True while a background Git refresh for this headless workspace is in flight.
    pub git_refreshing: bool,
    /// Cached directory existence probed off the UI thread (avoids synchronous `is_dir()` on sync ticks).
    pub root_dir_exists: bool,
    /// Chats whose queue was running when they were saved and waits for the missing folder.
    pub(super) held_queues: Vec<LocalSessionId>,
    /// Chats whose queue goes on once a new version took over.
    pub(super) held_for_change: Vec<LocalSessionId>,
    /// Memoized Remote Companion DTOs for archived chats keyed by a zero-alloc archive fingerprint.
    pub archived_dto_cache: Option<(u64, Arc<Vec<ArchivedChatSnapshot>>)>,
    /// Last slash command list each provider reported here, shown until a chat reports its own.
    known_commands: HashMap<ProviderId, Arc<[AgentCommand]>>,
    /// Expiry of the wake-up an eviction recheck is already scheduled for (see
    /// [`Self::wakeup_eviction_deadline`]), so repeated checks do not stack timers.
    pub eviction_recheck_at: Option<SystemTime>,
}

impl std::fmt::Debug for WorkspaceAgentRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorkspaceAgentRuntime")
            .field("load_state", &self.load_state)
            .field("session_count", &self.sessions.len())
            .finish_non_exhaustive()
    }
}

impl WorkspaceAgentRuntime {
    /// Creates a new runtime entry for `root_path` (canonicalized for stable deduplication).
    #[must_use]
    pub fn new(root_path: &Path, pinned_for_remote: bool) -> Self {
        let canonical = canonicalize_project_path(root_path);
        let workspace_id = workspace_id_for_path(&canonical);
        Self {
            workspace_id,
            root_path: canonical,
            saved: SavedChats::default(),
            load_state: StoreLoadState::Unloaded,
            sessions: Vec::new(),
            restoring_chats: HashSet::new(),
            chat_seq: 1,
            attached_windows: HashSet::new(),
            listed_by: HashSet::new(),
            pinned_for_remote,
            git_cache: None,
            git_refreshing: false,
            root_dir_exists: true,
            held_queues: Vec::new(),
            held_for_change: Vec::new(),
            archived_dto_cache: None,
            known_commands: HashMap::new(),
            eviction_recheck_at: None,
        }
    }

    /// Allocates a workspace-local chat identifier (`<provider>-<ts>-<seq>`) that is unused in
    /// this project (open, restoring, or archived).
    pub fn alloc_chat_id(&mut self, provider: ProviderId) -> String {
        loop {
            let seq = self.chat_seq;
            self.chat_seq = self.chat_seq.saturating_add(1);
            let id = creso_agents::next_chat_id(provider, seq);
            let in_use = self.sessions.iter().any(|s| s.chat_id == id)
                || self.restoring_chats.contains(&id)
                || self.saved.archived_chats().iter().any(|c| c.id == id);
            if !in_use {
                return id;
            }
        }
    }

    /// True if at least one desktop editor window is currently displaying this workspace.
    #[must_use]
    pub fn is_window_open(&self) -> bool {
        !self.attached_windows.is_empty()
    }

    /// True if any session in this workspace is currently connecting, working, awaiting approval,
    /// or performing a Codex rewind.
    #[must_use]
    pub fn has_active_work(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.run_state.is_busy() || session.rewinding)
    }

    /// True if changes of `CresoEdit`'s setup that an agent proposed wait for the user.
    #[must_use]
    pub fn has_open_setup(&self) -> bool {
        self.sessions.iter().any(|session| session.setup.is_open())
    }

    /// True if any session's agent still runs background tasks or waits for a wake-up.
    #[must_use]
    pub fn has_background_work(&self, now: SystemTime) -> bool {
        self.sessions
            .iter()
            .any(|session| session.background.keeps_alive(now))
    }

    /// True if any session runs in a live target of an extension.
    #[must_use]
    pub fn has_live_target(&self) -> bool {
        self.sessions.iter().any(AgentSessionState::has_live_target)
    }

    /// True if any session is waiting for a usage-limit reset to auto-continue.
    #[must_use]
    pub fn has_usage_limit_continues(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.usage_limit_continue.is_some())
    }

    /// True if the Remote Companion lists this workspace although no window shows it.
    ///
    /// Planned messages count like other keep-alive work, so a project that only waits to send
    /// one stays on the phone until it has been sent or removed.
    #[must_use]
    pub fn shows_without_window(&self, now: SystemTime) -> bool {
        self.pinned_for_remote
            || self.has_active_work()
            || self.has_open_setup()
            || self.has_background_work(now)
            || self.has_usage_limit_continues()
            || self.has_scheduled_prompts()
            || self.has_held_prompts()
    }

    /// True if Remote Companion snapshots include this workspace: an open window always counts;
    /// otherwise its folder must still exist and something must keep it listed.
    #[must_use]
    pub fn listed_in_companion(&self, now: SystemTime) -> bool {
        self.is_window_open() || (self.root_dir_exists && self.shows_without_window(now))
    }

    /// True if any session still has in-memory planned messages waiting for a wall-clock send.
    #[must_use]
    pub fn has_scheduled_prompts(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| !session.scheduled_prompts.is_empty())
    }

    /// True if a chat waits for a new version of the program that sends its messages. A queue that
    /// stopped for another reason, such as an error, waits for the user and keeps nothing alive.
    #[must_use]
    pub const fn has_held_prompts(&self) -> bool {
        !self.held_for_change.is_empty()
    }

    /// True when this runtime can safely be dropped from memory without interrupting remote access
    /// or in-flight agent turns.
    #[must_use]
    pub fn should_evict(&self, now: SystemTime) -> bool {
        !self.pinned_for_remote
            && self.attached_windows.is_empty()
            && self.listed_by.is_empty()
            && self.restoring_chats.is_empty()
            && self.load_state != StoreLoadState::Loading
            && !self.has_active_work()
            && !self.has_open_setup()
            && !self.has_live_target()
            && !self.has_background_work(now)
            && !self.has_scheduled_prompts()
            && !self.has_held_prompts()
            && !self.has_usage_limit_continues()
    }

    /// When the last pending wake-up of a workspace no window shows stops counting as pending,
    /// so the workspace can be checked for eviction again. `None` while a window shows it, it is
    /// pinned for Remote Companion, or no wake-up is pending.
    #[must_use]
    pub fn wakeup_eviction_deadline(&self, now: SystemTime) -> Option<SystemTime> {
        if self.is_window_open() || self.pinned_for_remote {
            return None;
        }
        self.sessions
            .iter()
            .filter_map(|session| session.background.wakeup(now))
            .filter_map(|wakeup| wakeup.at.checked_add(WAKEUP_GRACE))
            .max()
    }

    /// Counts the chats per status, for the tests that compare the copy with the logic.
    #[cfg(test)]
    #[must_use]
    pub fn status_counts(&self, profiles: &AgentProfilesConfig, now: SystemTime) -> StatusCounts {
        use creso_agents::AgentRunState;

        let mut counts = StatusCounts::default();
        for session in &self.sessions {
            if !session.ephemeral && !profiles.is_provider_enabled(session.provider) {
                continue;
            }
            match session.run_state {
                AgentRunState::Working | AgentRunState::Connecting => {
                    counts.working = counts.working.saturating_add(1);
                }
                AgentRunState::WaitingForApproval => {
                    counts.approvals = counts.approvals.saturating_add(1);
                }
                AgentRunState::Idle if session.has_background_work(now) => {
                    counts.background = counts.background.saturating_add(1);
                }
                AgentRunState::Idle | AgentRunState::Error => {}
            }
        }
        counts
    }

    /// Non-ephemeral sessions for currently enabled providers.
    pub fn visible_sessions<'a>(
        &'a self,
        profiles: &AgentProfilesConfig,
    ) -> impl DoubleEndedIterator<Item = &'a AgentSessionState> {
        self.sessions.iter().filter(move |session| {
            !session.ephemeral && profiles.is_provider_enabled(session.provider)
        })
    }

    /// Archived chats for currently enabled providers, plus chats imported from external tools.
    pub fn visible_archived_chats<'a>(
        &'a self,
        profiles: &'a AgentProfilesConfig,
    ) -> impl Iterator<Item = &'a ArchivedChat> {
        self.saved.archived_chats().iter().filter(move |chat| {
            chat.imported_from.is_some() || profiles.is_provider_enabled(chat.provider)
        })
    }

    #[must_use]
    pub fn session(&self, local_id: LocalSessionId) -> Option<&AgentSessionState> {
        self.sessions.iter().find(|s| s.local_id == local_id)
    }

    /// Slash commands for `session`: its own list once reported, otherwise the last list a chat
    /// of the same provider reported in this workspace.
    pub fn session_commands<'a>(&'a self, session: &'a AgentSessionState) -> &'a [AgentCommand] {
        session
            .commands
            .as_deref()
            .or_else(|| {
                self.known_commands
                    .get(&session.provider)
                    .map(AsRef::as_ref)
            })
            .unwrap_or_default()
    }

    /// The last slash commands each provider reported here.
    pub(crate) fn known_commands(
        &self,
    ) -> impl Iterator<Item = (ProviderId, &Arc<[AgentCommand]>)> {
        self.known_commands
            .iter()
            .map(|(provider, commands)| (*provider, commands))
    }

    /// Remembers the command list `local_id` reported for later chats of its provider.
    pub fn remember_commands(&mut self, local_id: LocalSessionId) {
        let Some(session) = self.sessions.iter().find(|s| s.local_id == local_id) else {
            return;
        };
        if let Some(commands) = &session.commands
            && self.known_commands.get(&session.provider) != Some(commands)
        {
            self.known_commands
                .insert(session.provider, Arc::clone(commands));
        }
    }

    pub fn session_mut(&mut self, local_id: LocalSessionId) -> Option<&mut AgentSessionState> {
        self.sessions.iter_mut().find(|s| s.local_id == local_id)
    }

    #[must_use]
    pub fn session_by_chat_id(&self, chat_id: &str) -> Option<&AgentSessionState> {
        self.sessions
            .iter()
            .find(|s| !s.ephemeral && s.chat_id == chat_id)
    }

    /// Adds the saved chats and the ones in `empty`, which are not saved, to the open ones.
    pub(super) fn take_loaded(
        &mut self,
        mut loaded: LoadedChats,
        empty: Vec<StoredChat>,
        mut alloc_dormant_id: impl FnMut() -> LocalSessionId,
    ) -> Restored {
        self.load_state = StoreLoadState::Loaded;
        let mut saved = std::mem::take(&mut loaded.chats);
        self.saved.take_loaded(&saved, loaded);
        saved.extend(empty.into_iter().map(|chat| SavedChat {
            chat,
            being_sent: Vec::new(),
            queue_paused: false,
            copy_of: None,
        }));
        let mut restored = Restored::default();
        // What happened in the open chats while the others were loaded is not saved yet.
        for session in self.sessions.iter().filter(|session| !session.ephemeral) {
            restored.changed.push(session.local_id);
        }
        for (saved, renumbered) in super::open_order::restore_order(saved) {
            if self.sessions.iter().any(|s| s.chat_id == saved.chat.id) {
                continue;
            }
            let id = alloc_dormant_id();
            let interrupted = saved.chat.turn_running;
            // Nobody knows whether the message before the queue arrived: the user decides first.
            let resumes = saved.chat.queue.resume && saved.being_sent.is_empty();
            let session = AgentSessionState::from_saved(id, saved);
            if resumes && !session.prompt_queue.is_empty() {
                restored.resuming.push(id);
            }
            if interrupted || renumbered {
                restored.changed.push(id);
            }
            restored.added.push(id);
            self.sessions.push(session);
        }
        restored
    }

    /// Total prompts waiting in the send queues of this workspace's chats.
    #[must_use]
    pub fn queued_prompt_count(&self) -> usize {
        self.sessions
            .iter()
            .map(|session| session.prompt_queue.len())
            .sum()
    }

    /// Removes one planned prompt, or all. Returns whether there was one.
    pub(super) fn cancel_scheduled(&mut self, local_id: LocalSessionId, id: Option<u64>) -> bool {
        if !self.can_save() {
            return false;
        }
        let Some(session) = self.session_mut(local_id) else {
            return false;
        };
        let queue = &mut session.scheduled_prompts;
        if let Some(id) = id {
            queue.remove(id).is_some()
        } else if queue.is_empty() {
            false
        } else {
            queue.clear();
            true
        }
    }

    /// Returns `local_id`s of every session whose subprocess can be parked right now.
    #[must_use]
    pub fn parkable_session_ids(
        &self,
        except: Option<LocalSessionId>,
        now: SystemTime,
    ) -> Vec<LocalSessionId> {
        self.sessions
            .iter()
            .filter(|session| except != Some(session.local_id) && session.can_park_subprocess(now))
            .map(|session| session.local_id)
            .collect()
    }
}

/// What loading a project added.
#[derive(Debug, Default)]
pub(super) struct Restored {
    /// The chats that were not open.
    pub added: Vec<LocalSessionId>,
    /// Those of them whose queue was running and goes on.
    pub resuming: Vec<LocalSessionId>,
    /// Chats that differ from what is saved.
    pub changed: Vec<LocalSessionId>,
}

/// Normalizes a workspace root path consistently across the registry and windows.
#[must_use]
pub fn normalize_workspace_path(path: &Path) -> PathBuf {
    canonicalize_project_path(path)
}

#[cfg(test)]
mod tests;
