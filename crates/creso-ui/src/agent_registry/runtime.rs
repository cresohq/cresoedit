//! GPUI-independent per-workspace agent runtime state.
//!
//! Each canonical workspace path owns at most one [`WorkspaceAgentRuntime`] inside the global
//! [`super::AgentRegistry`], acting as the single source of truth for both open desktop windows
//! and headless Remote Companion sessions.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::{
    AgentProfilesConfig, AgentRunState, ArchivedChat, LocalSessionId, ProviderId, StoredChat,
    WorkspaceChatStore,
};
use creso_core::canonicalize_project_path;
use creso_remote::{ArchivedChatSnapshot, GitOverviewDto, workspace_id_for_path};

use crate::agent_panel::AgentSessionState;

/// Persistence load lifecycle for a workspace's [`WorkspaceChatStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum StoreLoadState {
    #[default]
    Unloaded,
    Loading,
    Loaded,
}

/// Single source of truth for all agent chats and headless state belonging to one workspace root.
pub(crate) struct WorkspaceAgentRuntime {
    pub(crate) workspace_id: String,
    pub(crate) root_path: PathBuf,
    pub(crate) chat_store: WorkspaceChatStore,
    pub(crate) load_state: StoreLoadState,
    pub(crate) sessions: Vec<AgentSessionState>,
    pub(crate) restoring_chats: HashSet<String>,
    pub(crate) chat_seq: u64,
    /// Open `WindowId::as_u64()` values currently viewing this workspace.
    pub(crate) attached_windows: HashSet<u64>,
    /// Whether this workspace is pinned in `config.remote.pinned_projects`.
    pub(crate) pinned_for_remote: bool,
    /// Cached lightweight Git overview for headless Remote Companion access.
    pub(crate) git_cache: Option<GitOverviewDto>,
    /// True while a background Git refresh for this headless workspace is in flight.
    pub(crate) git_refreshing: bool,
    /// Cached directory existence probed off the UI thread (avoids synchronous `is_dir()` on sync ticks).
    pub(crate) root_dir_exists: bool,
    /// Memoized Remote Companion DTOs for archived chats keyed by a zero-alloc archive fingerprint.
    pub(crate) archived_dto_cache: Option<(u64, Arc<Vec<ArchivedChatSnapshot>>)>,
}

impl WorkspaceAgentRuntime {
    /// Creates a new runtime entry for `root_path` (canonicalized for stable deduplication).
    #[must_use]
    pub(crate) fn new(root_path: &Path, pinned_for_remote: bool) -> Self {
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
            archived_dto_cache: None,
        }
    }

    /// Allocates a workspace-local chat identifier (`<provider>-<seq>`).
    pub(crate) fn alloc_chat_id(&mut self, provider: ProviderId) -> String {
        let seq = self.chat_seq;
        self.chat_seq = self.chat_seq.saturating_add(1);
        WorkspaceChatStore::next_chat_id(provider, seq)
    }

    /// True if at least one desktop editor window is currently displaying this workspace.
    #[must_use]
    pub(crate) fn is_window_open(&self) -> bool {
        !self.attached_windows.is_empty()
    }

    /// True if any session in this workspace is currently connecting, working, awaiting approval,
    /// or performing a Codex rewind.
    #[must_use]
    pub(crate) fn has_active_work(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.run_state.is_busy() || session.rewinding)
    }

    /// True if any session still has in-memory planned messages waiting for a wall-clock send.
    #[must_use]
    pub(crate) fn has_scheduled_prompts(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| !session.scheduled_prompts.is_empty())
    }

    /// True while the one-second registry timer must keep running for this workspace.
    ///
    /// Planned messages send while CresoEdit runs, even if no window shows the workspace (for
    /// example a project pinned for Remote Companion); live elapsed timers need a window.
    #[must_use]
    pub(crate) fn needs_registry_timer(&self) -> bool {
        self.has_scheduled_prompts() || (self.is_window_open() && self.has_active_work())
    }

    /// True when this runtime can safely be dropped from memory without interrupting remote access
    /// or in-flight agent turns.
    #[must_use]
    pub(crate) fn should_evict(&self) -> bool {
        !self.pinned_for_remote
            && self.attached_windows.is_empty()
            && self.restoring_chats.is_empty()
            && self.load_state != StoreLoadState::Loading
            && !self.has_active_work()
            && !self.has_scheduled_prompts()
    }

    /// Returns `(working_or_connecting, waiting_for_approval)` counts for timer and badge updates.
    #[must_use]
    pub(crate) fn status_counts(&self, profiles: &AgentProfilesConfig) -> (usize, usize) {
        let mut working = 0_usize;
        let mut approvals = 0_usize;
        for session in &self.sessions {
            if !session.ephemeral && !profiles.is_provider_enabled(session.provider) {
                continue;
            }
            match session.run_state {
                AgentRunState::Working | AgentRunState::Connecting => {
                    working = working.saturating_add(1);
                }
                AgentRunState::WaitingForApproval => {
                    approvals = approvals.saturating_add(1);
                }
                AgentRunState::Idle | AgentRunState::Error => {}
            }
        }
        (working, approvals)
    }

    /// Non-ephemeral sessions for currently enabled providers.
    pub(crate) fn visible_sessions<'a>(
        &'a self,
        profiles: &AgentProfilesConfig,
    ) -> impl DoubleEndedIterator<Item = &'a AgentSessionState> {
        self.sessions.iter().filter(move |session| {
            !session.ephemeral && profiles.is_provider_enabled(session.provider)
        })
    }

    /// Archived chats in `chat_store` for currently enabled providers.
    pub(crate) fn visible_archived_chats<'a>(
        &'a self,
        profiles: &'a AgentProfilesConfig,
    ) -> impl Iterator<Item = &'a ArchivedChat> {
        self.chat_store
            .archived_chats()
            .iter()
            .filter(move |chat| profiles.is_provider_enabled(chat.provider))
    }

    #[must_use]
    pub(crate) fn session(&self, local_id: LocalSessionId) -> Option<&AgentSessionState> {
        self.sessions.iter().find(|s| s.local_id == local_id)
    }

    pub(crate) fn session_mut(
        &mut self,
        local_id: LocalSessionId,
    ) -> Option<&mut AgentSessionState> {
        self.sessions.iter_mut().find(|s| s.local_id == local_id)
    }

    #[must_use]
    pub(crate) fn session_by_chat_id(&self, chat_id: &str) -> Option<&AgentSessionState> {
        self.sessions
            .iter()
            .find(|s| !s.ephemeral && s.chat_id == chat_id)
    }

    /// Hydrates dormant persisted chats from disk without duplicating already-live sessions.
    ///
    /// Returns `true` if `chat_store` was modified during reconciliation and should be persisted.
    pub(crate) fn hydrate_from_store(
        &mut self,
        store: WorkspaceChatStore,
        mut alloc_dormant_id: impl FnMut() -> LocalSessionId,
    ) -> bool {
        self.chat_store = store;
        self.load_state = StoreLoadState::Loaded;

        let changed = self.reconcile_live_chat_titles();

        let stored_active: Vec<StoredChat> = self
            .chat_store
            .active_chats()
            .into_iter()
            .cloned()
            .collect();
        for chat in stored_active.into_iter().rev() {
            if self.sessions.iter().any(|s| s.chat_id == chat.id) {
                continue;
            }
            let dormant_id = alloc_dormant_id();
            self.sessions
                .push(AgentSessionState::from_stored(dormant_id, chat, false));
        }

        changed
    }

    /// Reconciles live in-memory chat titles/locks against the loaded [`WorkspaceChatStore`].
    pub(crate) fn reconcile_live_chat_titles(&mut self) -> bool {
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
            } else {
                if !has_title {
                    session.title = self.chat_store.next_chat_title();
                }
                if !session.messages.is_empty() {
                    self.chat_store.upsert(session.to_stored_chat(false));
                    changed = true;
                }
            }
        }
        changed
    }

    /// Saves all non-ephemeral sessions with messages without refreshing their activity times.
    /// Returns `true` if any session was written into `chat_store`.
    pub(crate) fn flush_sessions_into_store(&mut self) -> bool {
        let mut dirty = false;
        for session in &self.sessions {
            if session.ephemeral || session.messages.is_empty() {
                continue;
            }
            let stored = session.to_stored_chat(false);
            self.chat_store.upsert_preserving_timestamp(stored);
            dirty = true;
        }
        dirty
    }

    /// Returns `local_id`s of every session whose subprocess can be parked right now.
    #[must_use]
    pub(crate) fn parkable_session_ids(
        &self,
        except: Option<LocalSessionId>,
    ) -> Vec<LocalSessionId> {
        self.sessions
            .iter()
            .filter(|session| except != Some(session.local_id) && session.can_park_subprocess())
            .map(|session| session.local_id)
            .collect()
    }
}

/// Normalizes a workspace root path consistently across the registry and windows.
#[must_use]
pub(crate) fn normalize_workspace_path(path: &Path) -> PathBuf {
    canonicalize_project_path(path)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use creso_agents::{AgentRunState, ChatMessageRole, ProviderId, WorkspaceChatStore};

    use super::{StoreLoadState, WorkspaceAgentRuntime};
    use crate::agent_panel::AgentSessionState;

    fn make_session(local_id: u64, chat_id: &str, cwd: &Path) -> AgentSessionState {
        let mut s = AgentSessionState::new(
            local_id,
            chat_id.to_owned(),
            cwd.to_path_buf(),
            ProviderId::Codex,
            None,
            None,
            String::from("#1"),
        );
        s.run_state = AgentRunState::Idle;
        s.hub_connected = false;
        s
    }

    #[test]
    fn planned_messages_keep_the_timer_running_without_a_window() {
        let cwd = PathBuf::from("/nonexistent/creso-timer");
        let mut rt = WorkspaceAgentRuntime::new(&cwd, true);
        let mut busy = make_session(1, "codex-1", &cwd);
        busy.run_state = AgentRunState::Working;
        rt.sessions.push(busy);
        // Live elapsed counters are only drawn in a window.
        assert!(!rt.needs_registry_timer());
        rt.attached_windows.insert(7);
        assert!(rt.needs_registry_timer());
        rt.attached_windows.clear();

        let mut planned = make_session(2, "codex-2", &cwd);
        planned.scheduled_prompts.enqueue(
            String::from("later"),
            Vec::new(),
            std::time::SystemTime::UNIX_EPOCH,
        );
        rt.sessions.push(planned);
        assert!(rt.needs_registry_timer());
    }

    #[test]
    fn should_evict_respects_pin_windows_and_active_work() {
        let cwd = PathBuf::from("/nonexistent/creso-evict");
        let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
        assert!(rt.should_evict());

        // Pinned keeps headless runtime alive.
        rt.pinned_for_remote = true;
        assert!(!rt.should_evict());
        rt.pinned_for_remote = false;
        assert!(rt.should_evict());

        // Open window keeps runtime alive.
        rt.attached_windows.insert(42);
        assert!(rt.is_window_open());
        assert!(!rt.should_evict());
        rt.attached_windows.remove(&42);
        assert!(!rt.is_window_open());
        assert!(rt.should_evict());

        // Active working turn keeps runtime alive even without window or pin.
        let mut s = make_session(1, "codex-1", &cwd);
        s.run_state = AgentRunState::Working;
        rt.sessions.push(s);
        assert!(!rt.should_evict());

        // Rewinding also blocks eviction.
        if let Some(first) = rt.sessions.first_mut() {
            first.run_state = AgentRunState::Idle;
            first.rewinding = true;
        }
        assert!(!rt.should_evict());

        // Once idle and not rewinding, eviction is allowed.
        if let Some(first) = rt.sessions.first_mut() {
            first.rewinding = false;
        }
        assert!(rt.should_evict());
    }

    #[test]
    fn hydrate_from_store_skips_already_live_chats_for_seamless_handover() {
        let cwd = PathBuf::from("/nonexistent/creso-handover");
        let mut rt = WorkspaceAgentRuntime::new(&cwd, true);

        let mut live = make_session(10, "codex-live", &cwd);
        live.run_state = AgentRunState::Working;
        live.hub_connected = true;
        live.push_message(
            ChatMessageRole::User,
            String::from("hello"),
            Vec::new(),
            false,
        );
        let live_stored = live.to_stored_chat(false);
        rt.sessions.push(live);

        let mut stored_older = make_session(11, "codex-old", &cwd);
        stored_older.push_message(
            ChatMessageRole::User,
            String::from("old"),
            Vec::new(),
            false,
        );

        let mut store = WorkspaceChatStore::default();
        store.upsert(live_stored);
        store.upsert(stored_older.to_stored_chat(false));

        let mut next_dormant = 1_000_000_u64;
        rt.hydrate_from_store(store, || {
            let id = next_dormant;
            next_dormant += 1;
            id
        });

        assert_eq!(rt.load_state, StoreLoadState::Loaded);
        assert_eq!(rt.sessions.len(), 2);
        // Live session kept its live local_id and Working state without duplication.
        let kept_live = rt.session_by_chat_id("codex-live");
        assert!(
            kept_live.is_some_and(|s| s.local_id == 10 && s.run_state == AgentRunState::Working)
        );
        // Stored-only session hydrated as dormant.
        let hydrated = rt.session_by_chat_id("codex-old");
        assert!(hydrated.is_some_and(|s| s.local_id == 1_000_000 && !s.hub_connected));
    }

    #[test]
    fn flushing_live_chats_preserves_their_recorded_activity_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let project = tempfile::tempdir()?;
        let cwd = project.path();
        let store_dir = cwd.join("store");
        let mut runtime = WorkspaceAgentRuntime::new(cwd, true);
        let mut store = WorkspaceChatStore::default();

        for (local_id, chat_id, updated_at_secs) in [(1, "recent", 200), (2, "older", 100)] {
            let mut session = make_session(local_id, chat_id, cwd);
            session.push_message(
                ChatMessageRole::User,
                String::from("Hello"),
                Vec::new(),
                false,
            );
            let mut chat = session.to_stored_chat(false);
            chat.updated_at_secs = updated_at_secs;
            store.chats.push(chat);
        }

        let mut next_id = 100;
        runtime.hydrate_from_store(store, || {
            next_id += 1;
            next_id
        });
        let older = runtime
            .sessions
            .iter_mut()
            .find(|session| session.chat_id == "older")
            .ok_or("older chat missing")?;
        older.push_message(
            ChatMessageRole::Assistant,
            String::from("Saved reply"),
            Vec::new(),
            false,
        );

        assert!(runtime.flush_sessions_into_store());
        runtime.chat_store.save_to(&store_dir, cwd)?;
        let reloaded = WorkspaceChatStore::load_from(&store_dir, cwd);
        let activity: Vec<_> = reloaded
            .active_chats()
            .into_iter()
            .map(|chat| (chat.id.as_str(), chat.updated_at_secs, chat.messages.len()))
            .collect();
        assert_eq!(activity, [("recent", 200, 1), ("older", 100, 2)]);
        Ok(())
    }

    #[test]
    fn parkable_session_ids_skips_busy_rewinding_and_except() {
        let cwd = PathBuf::from("/nonexistent/creso-park");
        let mut rt = WorkspaceAgentRuntime::new(&cwd, true);

        let mut s1 = make_session(1, "c1", &cwd);
        s1.hub_connected = true;
        let mut s2 = make_session(2, "c2", &cwd);
        s2.hub_connected = true;
        s2.run_state = AgentRunState::Working;
        let mut s3 = make_session(3, "c3", &cwd);
        s3.hub_connected = true;
        s3.rewinding = true;
        let mut s4 = make_session(4, "c4", &cwd);
        s4.hub_connected = true;

        rt.sessions.extend([s1, s2, s3, s4]);
        assert_eq!(rt.parkable_session_ids(Some(1)), vec![4]);
        assert_eq!(rt.parkable_session_ids(None), vec![1, 4]);
    }
}
