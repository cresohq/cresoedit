//! Process-wide workspace-keyed agent session registry (`AgentRegistry`).
//!
//! Owns the single [`AgentHub`], per-workspace [`WorkspaceAgentRuntime`]s, chat persistence,
//! central event pump, and auto-parking after completed turns. Both desktop editor windows and
//! the Remote Companion server read and mutate the same live state, enabling seamless handover
//! between headless mobile chats and open desktop windows.

pub(crate) mod cli_cache;
pub(crate) mod commands;
pub(crate) mod events;
pub(crate) mod persistence;
pub(crate) mod remote_ops;
pub(crate) mod runtime;
pub(crate) mod snapshot;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_agents::{AgentHub, LocalSessionId, WorkspaceChatStore};
use creso_remote::WorkspaceSnapshot;
use gpui_kit::{App, BorrowAppContext, Global, Task, WindowId};

use crate::app_state::{AppState, SharedAgentProfiles};

pub(crate) use cli_cache::SharedCliState;
#[cfg(test)]
pub(crate) use events::sanitize_ai_commit_message;
pub(crate) use persistence::ChatPersistenceTracker;
pub(crate) use runtime::{StoreLoadState, WorkspaceAgentRuntime, normalize_workspace_path};
pub(crate) use snapshot::{build_workspace_snapshot, hash_workspace_remote_state};

/// Process-wide singleton managing all open and headless workspace agent runtimes.
pub(crate) struct AgentRegistry {
    pub(crate) hub: AgentHub,
    pub(crate) workspaces: BTreeMap<PathBuf, WorkspaceAgentRuntime>,
    pub(crate) session_index: HashMap<LocalSessionId, PathBuf>,
    pub(crate) persistence: ChatPersistenceTracker,
    dormant_seq: u64,
    pump_task: Option<Task<()>>,
    timer_task: Option<Task<()>>,
}

impl Global for AgentRegistry {}

impl AgentRegistry {
    /// Initializes the global [`AgentRegistry`] during app bootstrap and pre-registers any
    /// projects pinned for always-available Remote Companion access.
    pub(crate) fn init(pinned_projects: &[PathBuf], cx: &mut App) {
        let hub = AgentHub::new();
        let rx = hub.event_receiver();

        let pump_task = cx.spawn(async move |cx| {
            while let Ok(event) = rx.recv().await {
                cx.update(|cx| {
                    Self::apply_agent_event(event, cx);
                });
            }
        });

        cx.set_global(Self {
            hub,
            workspaces: BTreeMap::new(),
            session_index: HashMap::new(),
            persistence: ChatPersistenceTracker::default(),
            dormant_seq: 1_000_000,
            pump_task: Some(pump_task),
            timer_task: None,
        });

        Self::set_pinned_projects(pinned_projects, cx);
    }

    pub(crate) fn ensure_workspace_mut(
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
    pub(crate) fn workspace(&self, cwd: &Path) -> Option<&WorkspaceAgentRuntime> {
        let canonical = normalize_workspace_path(cwd);
        self.workspaces.get(&canonical)
    }

    /// Looks up a workspace root path by its deterministic `workspace_id`.
    #[must_use]
    pub(crate) fn workspace_path_by_id(&self, workspace_id: &str) -> Option<PathBuf> {
        self.workspaces
            .iter()
            .find(|(_, rt)| rt.workspace_id == workspace_id)
            .map(|(path, _)| path.clone())
    }

    /// Runs `f` on a mutable session inside `cwd`, notifying attached windows if `notify` is true.
    pub(crate) fn with_session_mut<R>(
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
    pub(crate) fn persist_live_session(cwd: &Path, local_id: LocalSessionId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(&canonical, local_id, cx);
        });
    }

    /// Switches an existing chat's account profile in place inside the global registry.
    pub(crate) fn switch_session_account(
        cwd: &Path,
        local_id: LocalSessionId,
        profile: &creso_agents::AccountProfile,
        spec: creso_agents::SessionLaunchSpec,
        was_connected: bool,
        cx: &mut App,
    ) -> Result<LocalSessionId, String> {
        if !cx.has_global::<Self>() {
            return Err(String::from("Agent registry unavailable."));
        }
        let canonical = normalize_workspace_path(cwd);
        let res = cx.update_global::<Self, _>(|reg, cx| {
            if was_connected {
                reg.hub.close_session(local_id);
            }
            match reg.hub.spawn_session(spec) {
                Ok(live_id) => {
                    if let Some(rt) = reg.workspaces.get_mut(&canonical)
                        && let Some(s) = rt.session_mut(local_id)
                    {
                        s.adopt_switched_account(live_id, profile);
                    }
                    reg.session_index.remove(&local_id);
                    reg.session_index.insert(live_id, canonical.clone());
                    reg.persist_live_session_inner(&canonical, live_id, cx);
                    Ok(live_id)
                }
                Err(err) => {
                    let msg = err.to_string();
                    if let Some(rt) = reg.workspaces.get_mut(&canonical)
                        && let Some(s) = rt.session_mut(local_id)
                    {
                        s.mark_account_switch_failed(profile, &msg);
                    }
                    reg.persist_live_session_inner(&canonical, local_id, cx);
                    Err(msg)
                }
            }
        });
        Self::ensure_working_timer_running(cx);
        Self::notify_workspace_windows(&canonical, cx);
        res
    }

    /// Starts a Codex thread rewind RPC on the global hub.
    pub(crate) fn rewind_session(
        local_id: LocalSessionId,
        plan: creso_agents::RewindPlan,
        cx: &App,
    ) -> Result<
        async_channel::Receiver<Result<creso_agents::RewindPlan, creso_agents::AgentError>>,
        creso_agents::AgentError,
    > {
        cx.global::<Self>().hub.rewind(local_id, plan)
    }

    /// Attaches a desktop window to `cwd`, loading its persisted chat store asynchronously if not
    /// already hydrated in memory.
    pub(crate) fn attach_window(cwd: &Path, window_id: WindowId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        let needs_load = cx.update_global::<Self, _>(|reg, _| {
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
    pub(crate) fn detach_window(cwd: &Path, window_id: WindowId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        let win_u64 = window_id.as_u64();
        cx.update_global::<Self, _>(|reg, _| {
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
                reg.hub.close_session(local_id);
                reg.session_index.remove(&local_id);
            }
        });
        Self::evict_if_unused(&canonical, cx);
    }

    /// Reconciles the set of projects pinned for always-available Remote Companion access.
    pub(crate) fn set_pinned_projects(pinned: &[PathBuf], cx: &mut App) {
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
    pub(crate) fn load_workspace_store_async(canonical_cwd: PathBuf, cx: &mut App) {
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

        let load_cwd = canonical_cwd.clone();
        cx.spawn(async move |cx| {
            let (dir_exists, loaded) = cx
                .background_executor()
                .spawn(async move {
                    let exists = load_cwd.is_dir();
                    let store = if exists {
                        WorkspaceChatStore::load_for_workspace(&load_cwd)
                    } else {
                        WorkspaceChatStore::default()
                    };
                    (exists, store)
                })
                .await;

            cx.update(|cx| {
                if !cx.has_global::<Self>() {
                    return;
                }
                cx.update_global::<Self, _>(|reg, cx| {
                    let mut next_dormant = reg.dormant_seq;
                    let mut newly_added_ids = Vec::new();
                    let changed = {
                        let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                            return;
                        };
                        rt.root_dir_exists = dir_exists;
                        let before_len = rt.sessions.len();
                        let changed = rt.hydrate_from_store(loaded, || {
                            let id = next_dormant;
                            next_dormant = next_dormant.saturating_add(1);
                            id
                        });
                        for s in rt.sessions.iter().skip(before_len) {
                            newly_added_ids.push(s.local_id);
                        }
                        changed
                    };
                    reg.dormant_seq = next_dormant;
                    for id in newly_added_ids {
                        reg.session_index.insert(id, canonical_cwd.clone());
                    }
                    if changed && let Some(rt) = reg.workspaces.get(&canonical_cwd) {
                        let snapshot = rt.chat_store.clone();
                        reg.persistence
                            .persist_async(canonical_cwd.clone(), snapshot, cx);
                    }
                });
                Self::reconcile_attached_window_selections(&canonical_cwd, cx);
                Self::notify_workspace_windows(&canonical_cwd, cx);
            });
        })
        .detach();
    }

    /// Computes a zero-allocation fingerprint of all Remote Companion-visible workspace state so
    /// periodic sync ticks skip building and cloning snapshots whenever nothing changed.
    pub(crate) fn remote_sync_fingerprint(
        open_window_git: &HashMap<PathBuf, creso_git::RepoSummary>,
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
            if !rt.is_window_open() && !rt.root_dir_exists {
                continue;
            }
            if !rt.is_window_open() && !rt.pinned_for_remote && !rt.has_active_work() {
                continue;
            }
            hash_workspace_remote_state(
                rt,
                profiles,
                cli_statuses,
                open_window_git.get(path),
                &mut hasher,
            );
        }
        hasher.finish()
    }

    /// Builds Remote Companion snapshots for all open, pinned, or busy workspaces.
    ///
    /// Also triggers on-demand headless Git probes for workspaces without an open window when
    /// `has_connected_clients` is true.
    pub(crate) fn build_remote_snapshots(
        open_window_git: &HashMap<PathBuf, creso_git::RepoSummary>,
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
                if !rt.is_window_open() && !rt.root_dir_exists {
                    continue;
                }
                if !rt.is_window_open() && !rt.pinned_for_remote && !rt.has_active_work() {
                    continue;
                }
                let live_git = open_window_git.get(path);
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
    pub(crate) fn set_codex_network_access_all(enabled: bool, cx: &App) {
        if cx.has_global::<Self>() {
            cx.global::<Self>()
                .hub
                .set_codex_network_access_all(enabled);
        }
    }

    /// Triggers a usage refresh on connected Codex sessions matching `profile_id`.
    pub(crate) fn refresh_codex_usage_for_profile(profile_id: &str, cx: &App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let reg = cx.global::<Self>();
        for rt in reg.workspaces.values() {
            for s in &rt.sessions {
                if s.hub_connected && s.profile_id.as_deref() == Some(profile_id) {
                    let _ = reg.hub.refresh_usage(s.local_id);
                }
            }
        }
    }

    /// Triggers a usage refresh on a single live session.
    pub(crate) fn refresh_usage(local_id: LocalSessionId, cx: &App) {
        if cx.has_global::<Self>() {
            let _ = cx.global::<Self>().hub.refresh_usage(local_id);
        }
    }

    /// Flushes all workspace chat stores synchronously and stops every agent subprocess during
    /// application quit (`⌘Q`).
    pub(crate) fn shutdown_all(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, _| {
            let paths: Vec<PathBuf> = reg.workspaces.keys().cloned().collect();
            for path in paths {
                if let Some(rt) = reg.workspaces.get_mut(&path)
                    && rt.flush_sessions_into_store()
                {
                    let snapshot = rt.chat_store.clone();
                    reg.persistence.flush_sync(&path, &snapshot);
                }
            }
            reg.pump_task = None;
            reg.timer_task = None;
            reg.hub.shutdown_all();
            reg.workspaces.clear();
            reg.session_index.clear();
        });
    }

    /// Flushes and removes a workspace runtime if it is neither pinned, open in a window, nor
    /// running active work.
    pub(crate) fn evict_if_unused(canonical_cwd: &Path, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, _| {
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
            if rt.flush_sessions_into_store() {
                reg.persistence.flush_sync(canonical_cwd, &rt.chat_store);
            }
            for s in &rt.sessions {
                if s.hub_connected {
                    reg.hub.close_session(s.local_id);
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
        let Some(rt) = self.workspaces.get_mut(canonical_cwd) else {
            return;
        };
        let Some(s) = rt.session(local_id) else {
            return;
        };
        if s.ephemeral || s.messages.is_empty() {
            return;
        }
        let stored = s.to_stored_chat(false);
        rt.chat_store.upsert(stored);
        let snapshot = rt.chat_store.clone();
        if throttle {
            self.persistence
                .persist_async_throttled(canonical_cwd.to_path_buf(), snapshot, cx);
        } else {
            self.persistence
                .persist_async(canonical_cwd.to_path_buf(), snapshot, cx);
        }
    }

    /// Starts the 1-second elapsed timer if any attached workspace has working/approval turns.
    pub(crate) fn ensure_working_timer_running(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        let any_active = cx.global::<Self>().workspaces.values().any(|rt| {
            let (w, a) = rt.status_counts(&profiles);
            (w > 0 || a > 0) && rt.is_window_open()
        });
        if !any_active {
            cx.update_global::<Self, _>(|reg, _| {
                reg.timer_task = None;
            });
            return;
        }
        if cx.global::<Self>().timer_task.is_some() {
            return;
        }
        let task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = cx.update(|cx| {
                    if !cx.has_global::<Self>() {
                        return false;
                    }
                    let profiles = cx
                        .try_global::<SharedAgentProfiles>()
                        .map_or_default(|g| g.config.clone());
                    let active_paths: Vec<PathBuf> = cx
                        .global::<Self>()
                        .workspaces
                        .iter()
                        .filter_map(|(path, rt)| {
                            let (w, a) = rt.status_counts(&profiles);
                            ((w > 0 || a > 0) && rt.is_window_open()).then(|| path.clone())
                        })
                        .collect();
                    if active_paths.is_empty() {
                        cx.update_global::<Self, _>(|reg, _| {
                            reg.timer_task = None;
                        });
                        false
                    } else {
                        for path in active_paths {
                            Self::notify_workspace_agent_surface(&path, cx);
                        }
                        true
                    }
                });
                if !keep_going {
                    break;
                }
            }
        });
        cx.update_global::<Self, _>(|reg, _| {
            reg.timer_task = Some(task);
        });
    }

    /// Notifies all desktop windows currently viewing `canonical_cwd`.
    ///
    /// **Must stay deferred** (`cx.defer` in [`Self::notify_workspace_windows_inner`]):
    /// calling `workspace.update` inline panics with "cannot update … while it is
    /// already being updated" when paste, streaming checkpoints, or git-stat
    /// refreshes nest into an existing [`CresoWorkspace`](crate::workspace::CresoWorkspace)
    /// lease. Do not "simplify" this back to a synchronous update.
    pub(crate) fn notify_workspace_windows(canonical_cwd: &Path, cx: &mut App) {
        Self::notify_workspace_windows_inner(canonical_cwd, false, true, cx);
    }

    /// Notifies only the render-isolated agent surfaces of windows viewing `canonical_cwd`
    /// (used for streaming deltas and the 1-second elapsed timer), escalating to a full
    /// workspace notify only when status-bar badge counts `(working, approvals)` actually changed.
    pub(crate) fn notify_workspace_agent_surface(canonical_cwd: &Path, cx: &mut App) {
        Self::notify_workspace_windows_inner(canonical_cwd, false, false, cx);
    }

    /// Notifies all desktop windows viewing `canonical_cwd` and forces a refresh of active chat
    /// changed-file Git stats (for example after an agent turn finishes).
    pub(crate) fn notify_workspace_windows_after_turn(canonical_cwd: &Path, cx: &mut App) {
        Self::notify_workspace_windows_inner(canonical_cwd, true, true, cx);
    }

    fn notify_workspace_windows_inner(
        canonical_cwd: &Path,
        bump_git_stats: bool,
        force_workspace: bool,
        cx: &mut App,
    ) {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return;
        }
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        let (attached, status_counts) = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .map_or_else(
                || (HashSet::new(), (0, 0)),
                |rt| (rt.attached_windows.clone(), rt.status_counts(&profiles)),
            );
        if attached.is_empty() {
            return;
        }
        let targets: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        cx.defer(move |cx| {
            for (handle, weak_ws) in targets {
                let _ = handle.update(cx, |_, window, cx| {
                    if let Some(ws) = weak_ws.upgrade() {
                        ws.update(cx, |ws, cx| {
                            if bump_git_stats {
                                ws.bump_chat_changed_files_stats(window, cx);
                            } else {
                                ws.refresh_active_chat_changed_files_stats(false, window, cx);
                            }
                            let notify_ws =
                                crate::agent_panel::should_notify_workspace_for_agent_update(
                                    ws.agents.last_notified_status_counts,
                                    status_counts,
                                    force_workspace,
                                );
                            ws.agents.last_notified_status_counts = status_counts;
                            if notify_ws {
                                cx.notify();
                            } else if ws.agents.fullscreen_open {
                                ws.agents
                                    .surfaces
                                    .fullscreen
                                    .update(cx, |_, cx| cx.notify());
                            } else if ws.config.agent_dock_visible {
                                ws.agents.surfaces.dock.update(cx, |_, cx| cx.notify());
                            }
                        });
                    }
                });
            }
        });
    }

    fn reconcile_attached_window_selections(canonical_cwd: &Path, cx: &mut App) {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return;
        }
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        let (attached, visible_chat_ids): (HashSet<u64>, Vec<String>) = {
            let Some(rt) = cx.global::<Self>().workspaces.get(canonical_cwd) else {
                return;
            };
            let ids = rt
                .visible_sessions(&profiles)
                .map(|s| s.chat_id.clone())
                .collect();
            (rt.attached_windows.clone(), ids)
        };
        if attached.is_empty() {
            return;
        }
        let targets: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        // Same deferral as [`Self::notify_workspace_windows`]: avoid nested
        // `CresoWorkspace` updates if this runs during an existing lease.
        cx.defer(move |cx| {
            for (handle, weak_ws) in targets {
                let visible = visible_chat_ids.clone();
                let _ = handle.update(cx, |_, window, cx| {
                    if let Some(ws) = weak_ws.upgrade() {
                        ws.update(cx, |this, cx| {
                            this.reconcile_active_chat_selection(&visible, window, cx);
                        });
                    }
                });
            }
        });
    }
}
