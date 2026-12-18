//! Process-wide workspace-keyed agent session registry (`AgentRegistry`).
//!
//! Owns the single [`AgentHub`], per-workspace [`WorkspaceAgentRuntime`]s, chat persistence,
//! central event pump, and auto-parking after completed turns. Both desktop editor windows and
//! the Remote Companion server read and mutate the same live state, enabling seamless handover
//! between headless mobile chats and open desktop windows.

mod archive;
pub mod archive_restore;
mod background;
mod background_follow;
mod chat_start;
pub mod cli_cache;
mod cli_detection;
pub mod commands;
pub mod desktop;
mod ephemeral;
pub mod events;
pub mod image_paste;
pub mod open_order;
mod parking;
pub mod persistence;
mod preferences;
mod provider_switch;
mod queue_policy;
mod quota;
mod reconnect;
mod remote_models;
pub mod remote_ops;
mod remote_prompt;
mod remote_queue;
mod rewind;
pub mod runtime;
mod scheduled;
pub mod snapshot;
pub mod targets;
mod turn_activity;
pub mod unattended;
mod usage_limit;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_agents::{AgentHub, LocalSessionId};
use creso_remote::WorkspaceSnapshot;
use gpui_kit::{AnyWeakEntity, App, BorrowAppContext, Global, Task, WindowId};

use background_follow::BackgroundFollows;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

pub use chat_start::ChatStart;
pub use cli_cache::SharedCliState;
pub use ephemeral::{EphemeralFailure, EphemeralRequest, EphemeralResult};
pub use events::sanitize_ai_commit_message;
use persistence::ChatPersistenceTracker;
pub use runtime::{StoreLoadState, WorkspaceAgentRuntime, normalize_workspace_path};
pub use snapshot::{build_workspace_snapshot, hash_workspace_remote_state};
pub use turn_activity::TurnActivity;
pub use unattended::{TurnEnd, UnattendedChat};

/// Maximum number of queued agent events processed in a single UI-thread turn before yielding
/// back to the native event loop so scrolling, dragging, and typing remain responsive under heavy
/// multi-window streaming bursts.
const AGENT_EVENT_BATCH_LIMIT: usize = 64;

/// Brief yield pause inserted between consecutive full event batches so input events and display
/// frames can be serviced on the main thread.
const AGENT_EVENT_BATCH_YIELD: Duration = Duration::from_millis(8);

/// Process-wide singleton managing all open and headless workspace agent runtimes.
pub struct AgentRegistry {
    pub hub: AgentHub,
    pub workspaces: BTreeMap<PathBuf, WorkspaceAgentRuntime>,
    pub session_index: HashMap<LocalSessionId, PathBuf>,
    persistence: ChatPersistenceTracker,
    archive_connections: HashMap<LocalSessionId, archive::ArchiveConnection>,
    dormant_seq: u64,
    pump_task: Option<Task<()>>,
    timer_task: Option<Task<()>>,
    usage_limit_timer_task: Option<Task<()>>,
    desktop_panels: HashMap<u64, AnyWeakEntity>,
    /// Terminal tabs that follow a background command, waiting for its end.
    background_follows: BackgroundFollows,
}

impl std::fmt::Debug for AgentRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AgentRegistry")
            .field("workspace_count", &self.workspaces.len())
            .finish_non_exhaustive()
    }
}

impl Global for AgentRegistry {}

impl AgentRegistry {
    /// Weak handles of the agent panels attached to desktop windows.
    pub const fn desktop_panels(&self) -> &HashMap<u64, AnyWeakEntity> {
        &self.desktop_panels
    }

    /// Initializes the global [`AgentRegistry`] during app bootstrap and pre-registers any
    /// projects pinned for always-available Remote Companion access.
    pub fn init(pinned_projects: &[PathBuf], cx: &mut App) {
        let hub = AgentHub::new();
        let rx = hub.event_receiver();

        let pump_task = cx.spawn(async move |cx| {
            while let Ok(first) = rx.recv().await {
                let mut batch = Vec::with_capacity(AGENT_EVENT_BATCH_LIMIT);
                batch.push(first);
                while batch.len() < AGENT_EVENT_BATCH_LIMIT {
                    match rx.try_recv() {
                        Ok(event) => batch.push(event),
                        Err(_) => break,
                    }
                }
                let hit_limit = batch.len() == AGENT_EVENT_BATCH_LIMIT;
                cx.update(|cx| {
                    Self::apply_agent_event_batch(batch, cx);
                });
                if hit_limit {
                    cx.background_executor()
                        .timer(AGENT_EVENT_BATCH_YIELD)
                        .await;
                }
            }
        });

        cx.set_global(Self {
            hub,
            workspaces: BTreeMap::new(),
            session_index: HashMap::new(),
            persistence: ChatPersistenceTracker::default(),
            archive_connections: HashMap::new(),
            dormant_seq: 1_000_000,
            pump_task: Some(pump_task),
            timer_task: None,
            usage_limit_timer_task: None,
            desktop_panels: HashMap::new(),
            background_follows: BackgroundFollows::default(),
        });

        Self::set_pinned_projects(pinned_projects, cx);
    }

    pub fn ensure_workspace_mut(
        &mut self,
        canonical_cwd: &Path,
        pinned: bool,
    ) -> &mut WorkspaceAgentRuntime {
        self.workspaces
            .entry(canonical_cwd.to_path_buf())
            .or_insert_with(|| WorkspaceAgentRuntime::new(canonical_cwd, pinned))
    }

    /// Returns a read-only reference to the runtime for `cwd`, if loaded.
    #[must_use]
    pub fn workspace(&self, cwd: &Path) -> Option<&WorkspaceAgentRuntime> {
        let canonical = normalize_workspace_path(cwd);
        self.workspaces.get(&canonical)
    }

    /// Looks up a workspace root path by its deterministic `workspace_id`.
    #[must_use]
    pub fn workspace_path_by_id(&self, workspace_id: &str) -> Option<PathBuf> {
        self.workspaces
            .iter()
            .find(|(_, rt)| rt.workspace_id == workspace_id)
            .map(|(path, _)| path.clone())
    }

    /// Runs `f` on a mutable session inside `cwd`, notifying attached windows if `notify` is true.
    pub fn with_session_mut<R>(
        cwd: &Path,
        local_id: LocalSessionId,
        notify: bool,
        cx: &mut App,
        f: impl FnOnce(&mut crate::agent_panel::AgentSessionState) -> R,
    ) -> Option<R> {
        if !cx.has_global::<Self>() {
            return None;
        }
        let canonical = normalize_workspace_path(cwd);
        let result = cx.update_global::<Self, _>(|reg, _| {
            let rt = reg.workspaces.get_mut(&canonical)?;
            let s = rt.session_mut(local_id)?;
            Some(f(s))
        });
        if notify && result.is_some() {
            Self::notify_workspace_windows(&canonical, cx);
        }
        result
    }

    /// Persists a single live session inside `cwd` asynchronously.
    pub fn persist_live_session(cwd: &Path, local_id: LocalSessionId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(&canonical, local_id, cx);
        });
    }

    /// Switches an existing chat's account profile in place.
    ///
    /// # Errors
    /// Returns an error if the registry or session target is unavailable, or the new CLI fails to start.
    pub fn switch_session_account(
        cwd: &Path,
        local_id: LocalSessionId,
        profile: &creso_agents::AccountProfile,
        mut spec: creso_agents::SessionLaunchSpec,
        was_connected: bool,
        cx: &mut App,
    ) -> Result<LocalSessionId, String> {
        if !cx.has_global::<Self>() {
            return Err(String::from("Agent registry unavailable."));
        }
        let canonical = normalize_workspace_path(cwd);
        let session_meta = cx
            .global::<Self>()
            .workspace(&canonical)
            .and_then(|rt| rt.session(local_id))
            .map(|s| {
                let target_loc = s
                    .target
                    .as_ref()
                    .map(|target| target.location().map(Path::to_path_buf));
                (
                    s.chat_id.clone(),
                    s.cwd.clone(),
                    target_loc,
                    s.profile_id.clone(),
                )
            });
        if let (Some(meta), Some(profiles)) =
            (&session_meta, cx.try_global::<SharedAgentProfiles>())
        {
            reconnect::fit_account_switch_spec(&mut spec, meta.3.as_deref(), &profiles.config);
        }
        let start_model = spec.initial_model.clone();
        let mcp = match session_meta {
            Some((_, _, Some(location), _)) => {
                spec.cwd = location?;
                spec.restore_cwd = None;
                crate::host::SessionMcp::default()
            }
            Some((chat_id, run_cwd, None, _)) => {
                crate::host::attach(&mut spec, &canonical, &run_cwd, &chat_id, cx)
            }
            None => crate::host::SessionMcp::default(),
        };
        let res = cx.update_global::<Self, _>(|reg, cx| {
            if was_connected {
                reg.close_hub_session(local_id);
            }
            match reg.hub.spawn_session(spec) {
                Ok(live_id) => {
                    if let Some(rt) = reg.workspaces.get_mut(&canonical)
                        && let Some(s) = rt.session_mut(local_id)
                    {
                        s.adopt_switched_account(live_id, profile);
                        s.selected_model = start_model;
                        s.set_mcp(mcp);
                    }
                    reg.session_index.remove(&local_id);
                    reg.session_index.insert(live_id, canonical.clone());
                    reg.persist_live_session_inner(&canonical, live_id, cx);
                    Ok(live_id)
                }
                Err(err) => {
                    let msg = err.to_string();
                    let mut failed_chat_id = None;
                    if let Some(rt) = reg.workspaces.get_mut(&canonical)
                        && let Some(s) = rt.session_mut(local_id)
                    {
                        failed_chat_id = Some(s.chat_id.clone());
                        s.mark_account_switch_failed(profile, &msg);
                        s.selected_model = start_model;
                    }
                    if let Some(chat_id) = failed_chat_id {
                        crate::host::revoke_chat(&canonical, &chat_id, cx);
                    }
                    reg.persist_live_session_inner(&canonical, local_id, cx);
                    Err(msg)
                }
            }
        });
        Self::reschedule_usage_limit_timer(cx);
        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(&canonical, cx);
        res
    }

    /// Attaches a desktop window to `cwd` and loads its persisted chats on demand.
    pub fn attach_window(cwd: &Path, window_id: WindowId, panel: AnyWeakEntity, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        let needs_load = cx.update_global::<Self, _>(|reg, _| {
            reg.desktop_panels.insert(window_id.as_u64(), panel);
            let rt = reg.ensure_workspace_mut(&canonical, false);
            rt.attached_windows.insert(window_id.as_u64());
            rt.load_state == StoreLoadState::Unloaded
        });
        if needs_load {
            Self::load_workspace_store_async(canonical.clone(), cx);
        }
        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(&canonical, cx);
    }

    /// Detaches a desktop window from `cwd` (on project switch or window close).
    ///
    /// Cancels any window-owned ephemeral commit sessions and evicts the workspace runtime only
    /// if it is neither pinned for remote access nor running an active agent turn.
    pub fn detach_window(cwd: &Path, window_id: WindowId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        let win_u64 = window_id.as_u64();
        cx.update_global::<Self, _>(|reg, _| {
            reg.desktop_panels.remove(&win_u64);
            let mut ephemeral_to_close = Vec::new();
            if let Some(rt) = reg.workspaces.get_mut(&canonical) {
                rt.attached_windows.remove(&win_u64);
                for s in &rt.sessions {
                    if s.ephemeral && s.owner_window_id == Some(win_u64) {
                        ephemeral_to_close.push(s.local_id);
                    }
                }
                rt.sessions
                    .retain(|s| !(s.ephemeral && s.owner_window_id == Some(win_u64)));
            }
            for local_id in ephemeral_to_close {
                reg.close_hub_session(local_id);
                reg.session_index.remove(&local_id);
            }
        });
        Self::evict_if_unused(&canonical, cx);
    }

    /// Reconciles the set of projects pinned for always-available Remote Companion access.
    pub fn set_pinned_projects(pinned: &[PathBuf], cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical_set: HashSet<PathBuf> = pinned
            .iter()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| normalize_workspace_path(p))
            .collect();

        let (to_load, to_evict) = cx.update_global::<Self, _>(|reg, _| {
            let mut to_load = Vec::new();
            let mut to_evict = Vec::new();

            for (path, rt) in &mut reg.workspaces {
                let now_pinned = canonical_set.contains(path);
                rt.pinned_for_remote = now_pinned;
                if rt.should_evict() {
                    to_evict.push(path.clone());
                }
            }

            for path in &canonical_set {
                let rt = reg.ensure_workspace_mut(path, true);
                rt.pinned_for_remote = true;
                if rt.load_state == StoreLoadState::Unloaded {
                    to_load.push(path.clone());
                }
            }
            (to_load, to_evict)
        });

        for path in to_evict {
            Self::evict_if_unused(&path, cx);
        }
        for path in to_load {
            Self::load_workspace_store_async(path, cx);
        }
    }

    /// Loads `WorkspaceChatStore` for `canonical_cwd` off the UI thread and hydrates dormant chats.
    pub fn load_workspace_store_async(canonical_cwd: PathBuf, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let should_start = cx.update_global::<Self, _>(|reg, _| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return false;
            };
            if rt.load_state != StoreLoadState::Unloaded {
                return false;
            }
            rt.load_state = StoreLoadState::Loading;
            true
        });
        if !should_start {
            return;
        }

        let load = cx
            .global::<Self>()
            .persistence
            .load_task(canonical_cwd.clone(), cx);
        cx.spawn(async move |cx| {
            let (dir_exists, mut loaded) = load.await;

            cx.update(|cx| {
                if !cx.has_global::<Self>() {
                    return;
                }
                let left_ollama = reconnect::leave_vanished_ollama_profiles(&mut loaded.chats, cx);
                let (resume_queues, newly_added_ids) = cx.update_global::<Self, _>(|reg, cx| {
                    let mut next_dormant = reg.dormant_seq;
                    let mut newly_added_ids = Vec::new();
                    let changed = {
                        let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                            return (Vec::new(), Vec::new());
                        };
                        rt.root_dir_exists = dir_exists;
                        let before_len = rt.sessions.len();
                        let changed = rt.hydrate_from_store(loaded, || {
                            let id = next_dormant;
                            next_dormant = next_dormant.saturating_add(1);
                            id
                        }) || left_ollama;
                        for s in rt.sessions.iter().skip(before_len) {
                            newly_added_ids.push(s.local_id);
                        }
                        changed
                    };
                    reg.dormant_seq = next_dormant;
                    for id in &newly_added_ids {
                        reg.session_index.insert(*id, canonical_cwd.clone());
                    }
                    if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
                        && rt.chat_store.load_error().is_none()
                        && (changed || rt.chat_store.has_pending_archive_write())
                    {
                        let snapshot = rt.chat_store.take_persist_snapshot();
                        reg.persistence
                            .persist_async(canonical_cwd.clone(), snapshot, cx);
                    }
                    let Some(rt) = reg.workspaces.get(&canonical_cwd) else {
                        return (Vec::new(), newly_added_ids);
                    };
                    let resume = rt.sessions_resuming_queue(&newly_added_ids);
                    tracing::info!(
                        cwd = %canonical_cwd.display(),
                        chats = rt.sessions.len(),
                        queued = rt.queued_prompt_count(),
                        resuming_chats = resume.len(),
                        "Restored agent chat queues"
                    );
                    (resume, newly_added_ids)
                });
                if !newly_added_ids.is_empty() {
                    // Restored chats show their provider's install state.
                    SharedCliState::ensure_detected(cx);
                }
                Self::seed_cached_quota_for_sessions(&canonical_cwd, &newly_added_ids, cx);
                for local_id in resume_queues {
                    Self::start_prompt_queue(&canonical_cwd, local_id, cx);
                }
                // Restored planned messages need the registry timer to send on time.
                Self::ensure_working_timer_running(cx);
                Self::reconcile_attached_window_selections(&canonical_cwd, cx);
                Self::notify_workspace_windows(&canonical_cwd, cx);
                Self::evict_if_unused(&canonical_cwd, cx);
            });
        })
        .detach();
    }

    /// Computes a zero-allocation fingerprint of all Remote Companion-visible workspace state so
    /// periodic sync ticks skip building and cloning snapshots whenever nothing changed.
    pub fn remote_sync_fingerprint(
        open_window_git: &HashMap<PathBuf, std::sync::Arc<creso_git::RepoSummary>>,
        has_connected_clients: bool,
        cx: &App,
    ) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        has_connected_clients.hash(&mut hasher);
        if !cx.has_global::<Self>() {
            return hasher.finish();
        }
        let default_profiles = creso_agents::AgentProfilesConfig::default();
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or(&default_profiles, |g| &g.config);
        let default_cli = BTreeMap::new();
        let cli_statuses = cx
            .try_global::<SharedCliState>()
            .map_or(&default_cli, |g| &g.cli_statuses);

        let reg = cx.global::<Self>();
        for (path, rt) in &reg.workspaces {
            if !rt.listed_in_companion() {
                continue;
            }
            hash_workspace_remote_state(
                rt,
                profiles,
                cli_statuses,
                open_window_git.get(path).map(std::sync::Arc::as_ref),
                &mut hasher,
            );
        }
        hasher.finish()
    }

    /// Builds Remote Companion snapshots for all open, pinned, or busy workspaces.
    ///
    /// Also triggers on-demand headless Git probes for workspaces without an open window when
    /// `has_connected_clients` is true.
    pub fn build_remote_snapshots(
        open_window_git: &HashMap<PathBuf, std::sync::Arc<creso_git::RepoSummary>>,
        has_connected_clients: bool,
        cx: &mut App,
    ) -> BTreeMap<String, WorkspaceSnapshot> {
        if !cx.has_global::<Self>() {
            return BTreeMap::new();
        }
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        let cli_statuses = cx
            .try_global::<SharedCliState>()
            .map_or_default(|g| g.cli_statuses.clone());

        let (snapshots, headless_git_needed) = cx.update_global::<Self, _>(|reg, _| {
            let mut snapshots = BTreeMap::new();
            let mut headless_git_needed = Vec::new();

            for (path, rt) in &mut reg.workspaces {
                if !rt.listed_in_companion() {
                    continue;
                }
                let live_git = open_window_git.get(path).map(std::sync::Arc::as_ref);
                if live_git.is_none()
                    && !rt.is_window_open()
                    && has_connected_clients
                    && rt.git_cache.is_none()
                    && !rt.git_refreshing
                {
                    headless_git_needed.push(path.clone());
                }
                let snap = build_workspace_snapshot(rt, &profiles, &cli_statuses, live_git);
                snapshots.insert(rt.workspace_id.clone(), snap);
            }
            (snapshots, headless_git_needed)
        });

        for path in headless_git_needed {
            Self::refresh_headless_git_async(path, cx);
        }

        snapshots
    }

    /// Broadcasts `codex_network_access` changes to all live sessions in the hub.
    pub fn set_codex_network_access_all(enabled: bool, cx: &App) {
        if cx.has_global::<Self>() {
            cx.global::<Self>()
                .hub
                .set_codex_network_access_all(enabled);
        }
    }

    /// Flushes all workspace chat stores synchronously and stops every agent subprocess during
    /// application quit (`⌘Q`).
    pub fn shutdown_all(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, _| {
            let paths: Vec<PathBuf> = reg.workspaces.keys().cloned().collect();
            for path in paths {
                if let Some(rt) = reg.workspaces.get_mut(&path)
                    && rt.load_state == StoreLoadState::Loaded
                    && rt.chat_store.load_error().is_none()
                    && (rt.flush_sessions_into_store() || rt.chat_store.has_pending_archive_write())
                {
                    tracing::info!(
                        cwd = %path.display(),
                        chats = rt.chat_store.chats.len(),
                        queued = rt.queued_prompt_count(),
                        "Saving agent chats before quit"
                    );
                    let snapshot = rt.chat_store.take_persist_snapshot();
                    reg.persistence.flush_sync(&path, snapshot);
                }
            }
            reg.persistence.flush_pending();
            reg.pump_task = None;
            reg.timer_task = None;
            reg.usage_limit_timer_task = None;
            reg.hub.shutdown_all();
            reg.archive_connections.clear();
            reg.workspaces.clear();
            reg.session_index.clear();
        });
    }

    /// Flushes and removes a workspace runtime if it is neither pinned, open in a window, nor
    /// running active or background work.
    pub fn evict_if_unused(canonical_cwd: &Path, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        Self::schedule_wakeup_eviction_recheck(canonical_cwd, cx);
        cx.update_global::<Self, _>(|reg, cx| {
            let should_evict = reg
                .workspaces
                .get(canonical_cwd)
                .is_some_and(WorkspaceAgentRuntime::should_evict);
            if !should_evict {
                return;
            }
            let Some(mut rt) = reg.workspaces.remove(canonical_cwd) else {
                return;
            };
            if rt.load_state == StoreLoadState::Loaded
                && rt.chat_store.load_error().is_none()
                && (rt.flush_sessions_into_store() || rt.chat_store.has_pending_archive_write())
            {
                let snapshot = rt.chat_store.take_persist_snapshot();
                reg.persistence
                    .persist_async(canonical_cwd.to_path_buf(), snapshot, cx);
            }
            for s in &rt.sessions {
                if s.hub_connected {
                    reg.close_hub_session(s.local_id);
                }
                reg.session_index.remove(&s.local_id);
            }
        });
    }

    pub(super) fn persist_live_session_inner(
        &mut self,
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &App,
    ) {
        self.persist_live_session_snapshot(canonical_cwd, local_id, false, cx);
    }

    /// Upserts the live chat and schedules a throttled disk checkpoint for crash recovery.
    pub(super) fn persist_live_session_throttled(
        &mut self,
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &App,
    ) {
        self.persist_live_session_snapshot(canonical_cwd, local_id, true, cx);
    }

    fn persist_live_session_snapshot(
        &mut self,
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        throttle: bool,
        cx: &App,
    ) {
        if throttle && !self.persistence.can_schedule_stream_persist(canonical_cwd) {
            return;
        }
        let Some(rt) = self.workspaces.get_mut(canonical_cwd) else {
            return;
        };
        if rt.load_state != StoreLoadState::Loaded || rt.chat_store.load_error().is_some() {
            return;
        }
        if !rt.store_session(local_id) {
            return;
        }
        let snapshot = rt.chat_store.take_persist_snapshot();
        if throttle {
            self.persistence
                .persist_async_throttled(canonical_cwd.to_path_buf(), snapshot, cx);
        } else {
            self.persistence
                .persist_async(canonical_cwd.to_path_buf(), snapshot, cx);
        }
    }
}
