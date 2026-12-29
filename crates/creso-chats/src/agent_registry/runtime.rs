//! GPUI-independent per-workspace agent runtime state.
//!
//! Each canonical workspace path owns at most one [`WorkspaceAgentRuntime`] inside the global
//! [`super::AgentRegistry`], acting as the single source of truth for both open desktop windows
//! and headless Remote Companion sessions.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::{
    AgentCommand, AgentProfilesConfig, AgentRunState, ArchivedChat, LocalSessionId, ProviderId,
    StoredChat, WAKEUP_GRACE, WorkspaceChatStore,
};
use creso_core::canonicalize_project_path;
use creso_remote::{ArchivedChatSnapshot, GitOverviewDto, workspace_id_for_path};

use crate::agent_panel::AgentSessionState;

/// Persistence load lifecycle for a workspace's [`WorkspaceChatStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoreLoadState {
    #[default]
    Unloaded,
    Loading,
    Loaded,
}

/// How many chats of a workspace are in each status the status bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusCounts {
    /// Running a turn or connecting.
    pub working: usize,
    /// Waiting for the user's approval.
    pub approvals: usize,
    /// Between turns, with background tasks running or a wake-up pending.
    pub background: usize,
}

/// Single source of truth for all agent chats and headless state belonging to one workspace root.
pub struct WorkspaceAgentRuntime {
    pub workspace_id: String,
    pub root_path: PathBuf,
    pub chat_store: WorkspaceChatStore,
    pub load_state: StoreLoadState,
    pub sessions: Vec<AgentSessionState>,
    pub restoring_chats: HashSet<String>,
    pub chat_seq: u64,
    /// Open `WindowId::as_u64()` values currently viewing this workspace.
    pub attached_windows: HashSet<u64>,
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
            chat_store: WorkspaceChatStore::default(),
            load_state: StoreLoadState::Unloaded,
            sessions: Vec::new(),
            restoring_chats: HashSet::new(),
            chat_seq: 1,
            attached_windows: HashSet::new(),
            pinned_for_remote,
            git_cache: None,
            git_refreshing: false,
            root_dir_exists: true,
            held_queues: Vec::new(),
            archived_dto_cache: None,
            known_commands: HashMap::new(),
            eviction_recheck_at: None,
        }
    }

    /// Allocates a workspace-local chat identifier (`<provider>-<seq>`).
    pub fn alloc_chat_id(&mut self, provider: ProviderId) -> String {
        let seq = self.chat_seq;
        self.chat_seq = self.chat_seq.saturating_add(1);
        WorkspaceChatStore::next_chat_id(provider, seq)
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
        self.sessions.iter().any(|session| {
            session
                .target
                .as_ref()
                .is_some_and(super::targets::Target::is_live)
        })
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
            || self.has_background_work(now)
            || self.has_usage_limit_continues()
            || self.has_scheduled_prompts()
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

    /// True while the one-second registry timer must keep running for this workspace.
    ///
    /// Planned messages send while CresoEdit runs, even if no window shows the workspace (for
    /// example a project pinned for Remote Companion); live elapsed timers need a window.
    #[must_use]
    pub fn needs_registry_timer(&self) -> bool {
        self.has_scheduled_prompts() || (self.is_window_open() && self.has_active_work())
    }

    /// True when this runtime can safely be dropped from memory without interrupting remote access
    /// or in-flight agent turns.
    #[must_use]
    pub fn should_evict(&self, now: SystemTime) -> bool {
        !self.pinned_for_remote
            && self.attached_windows.is_empty()
            && self.restoring_chats.is_empty()
            && self.load_state != StoreLoadState::Loading
            && !self.has_active_work()
            && !self.has_live_target()
            && !self.has_background_work(now)
            && !self.has_scheduled_prompts()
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

    /// Counts the chats per status for the status bar badge.
    #[must_use]
    pub fn status_counts(&self, profiles: &AgentProfilesConfig, now: SystemTime) -> StatusCounts {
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

    /// Archived chats in `chat_store` for currently enabled providers.
    pub fn visible_archived_chats<'a>(
        &'a self,
        profiles: &'a AgentProfilesConfig,
    ) -> impl Iterator<Item = &'a ArchivedChat> {
        self.chat_store
            .archived_chats()
            .iter()
            .filter(move |chat| profiles.is_provider_enabled(chat.provider))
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

    /// Hydrates dormant persisted chats from disk without duplicating already-live sessions.
    ///
    /// Returns `true` if `chat_store` was modified during reconciliation and should be persisted.
    pub fn hydrate_from_store(
        &mut self,
        store: WorkspaceChatStore,
        mut alloc_dormant_id: impl FnMut() -> LocalSessionId,
    ) -> bool {
        self.chat_store = store;
        self.load_state = StoreLoadState::Loaded;

        let mut changed = self.reconcile_live_chat_titles();

        let stored_active: Vec<StoredChat> = self
            .chat_store
            .active_chats()
            .into_iter()
            .cloned()
            .collect();
        let ordered = super::open_order::restore_order(stored_active);
        // Save the open times given to chats that had none, so the order survives restarts.
        for chat in &ordered {
            if let Some(saved) = self
                .chat_store
                .chats
                .iter_mut()
                .find(|saved| saved.id == chat.id && saved.opened_at_ms != chat.opened_at_ms)
            {
                saved.opened_at_ms = chat.opened_at_ms;
                changed = true;
            }
        }
        for chat in ordered {
            if self.sessions.iter().any(|s| s.chat_id == chat.id) {
                continue;
            }
            let dormant_id = alloc_dormant_id();
            self.sessions
                .push(AgentSessionState::from_stored(dormant_id, chat, false));
        }

        changed
    }

    /// Total prompts waiting in the send queues of this workspace's chats.
    #[must_use]
    pub fn queued_prompt_count(&self) -> usize {
        self.sessions
            .iter()
            .map(|session| session.prompt_queue.len())
            .sum()
    }

    /// Returns the restored dormant sessions among `ids` whose queue was still draining when the
    /// chat was saved, so reopening the workspace keeps sending those prompts.
    #[must_use]
    pub fn sessions_resuming_queue(&self, ids: &[LocalSessionId]) -> Vec<LocalSessionId> {
        ids.iter()
            .copied()
            .filter(|id| {
                self.session(*id).is_some_and(|session| {
                    !session.hub_connected
                        && !session.prompt_queue.is_empty()
                        && self
                            .chat_store
                            .chats
                            .iter()
                            .any(|chat| chat.id == session.chat_id && chat.queue.resume)
                })
            })
            .collect()
    }

    /// Reconciles live in-memory chat titles/locks against the loaded [`WorkspaceChatStore`].
    pub fn reconcile_live_chat_titles(&mut self) -> bool {
        let mut changed = false;
        for session in &mut self.sessions {
            if session.ephemeral {
                continue;
            }
            let has_title = !session.title.starts_with('#');
            if let Some(stored) = self
                .chat_store
                .chats
                .iter_mut()
                .find(|chat| chat.id == session.chat_id)
            {
                if has_title && stored.title != session.title {
                    stored.title.clone_from(&session.title);
                    changed = true;
                }
                if session.title_locked && !stored.title_locked {
                    stored.title_locked = true;
                    changed = true;
                } else if !session.title_locked {
                    session.title_locked = stored.title_locked;
                }
                session.title.clone_from(&stored.title);
                // The open chat was made from the stored one, so its mark is the newer one.
                if stored.marked != session.marked {
                    stored.marked = session.marked;
                    changed = true;
                }
            } else {
                if !has_title {
                    session.title = self.chat_store.next_chat_title();
                }
                if session.has_persistable_content() {
                    self.chat_store.upsert(session.to_stored_chat(false));
                    changed = true;
                }
            }
        }
        changed
    }

    /// Saves all non-ephemeral sessions with messages without refreshing their activity times.
    /// Returns `true` if any session was written into `chat_store`.
    pub fn flush_sessions_into_store(&mut self) -> bool {
        let mut dirty = false;
        for session in &self.sessions {
            if !should_store_session(&self.chat_store, session) {
                continue;
            }
            let stored = self.to_stored(session);
            self.chat_store.upsert_preserving_timestamp(stored);
            dirty = true;
        }
        dirty
    }

    /// Writes one session into `chat_store`, refreshing its activity time.
    /// Returns `false` when the session has nothing worth storing.
    pub fn store_session(&mut self, local_id: LocalSessionId) -> bool {
        let Some(stored) = self
            .session(local_id)
            .filter(|session| should_store_session(&self.chat_store, session))
            .map(|session| self.to_stored(session))
        else {
            return false;
        };
        self.chat_store.upsert(stored);
        true
    }

    /// Remove one scheduled prompt (or all) and capture the recovery checkpoint.
    pub(super) fn cancel_scheduled(
        &mut self,
        local_id: LocalSessionId,
        id: Option<u64>,
    ) -> Option<creso_agents::ChatStorePersistSnapshot> {
        if self.load_state != StoreLoadState::Loaded || self.chat_store.load_error().is_some() {
            return None;
        }
        let queue = &mut self.session_mut(local_id)?.scheduled_prompts;
        if let Some(id) = id {
            queue.remove(id)?;
        } else if queue.is_empty() {
            return None;
        } else {
            queue.clear();
        }
        self.store_session(local_id)
            .then(|| self.chat_store.take_persist_snapshot())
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

/// A chat is stored once it has content, and stays updated after that so emptying its queue is
/// saved too. Ephemeral helper sessions are never stored.
fn should_store_session(store: &WorkspaceChatStore, session: &AgentSessionState) -> bool {
    !session.ephemeral
        && (session.has_persistable_content()
            || store.chats.iter().any(|chat| chat.id == session.chat_id))
}

/// Normalizes a workspace root path consistently across the registry and windows.
#[must_use]
pub fn normalize_workspace_path(path: &Path) -> PathBuf {
    canonicalize_project_path(path)
}

#[cfg(test)]
mod tests;
