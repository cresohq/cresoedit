//! Process-wide workspace-keyed agent session registry (`AgentRegistry`).
//!
//! Owns the single [`AgentHub`], per-workspace [`WorkspaceAgentRuntime`]s, chat persistence,
//! central event pump, and auto-parking after completed turns. Both desktop editor windows and
//! the Remote Companion server read and mutate the same live state, enabling seamless handover
//! between headless mobile chats and open desktop windows.

pub mod account_switch;
mod agents_snapshot;
mod alone;
mod archive;
pub mod archive_restore;
mod background;
mod background_follow;
mod chat_start;
pub mod cli_cache;
mod cli_detection;
pub mod commands;
pub mod delegation;
mod ephemeral;
pub mod events;
mod external_import;
pub mod going_on;
pub mod image_paste;
mod listed;
mod mark;
mod missing_folder;
pub mod open_order;
mod parking;
pub mod persistence;
mod plan_rejection;
mod preferences;
#[cfg(test)]
mod prompt_suggestions_tests;
mod provider_switch;
mod queue_policy;
mod quota;
mod reconnect;
mod remote_mentions;
mod remote_models;
pub mod remote_ops;
mod remote_prompt;
mod remote_queue;
mod rewind;
pub mod runtime;
mod saved;
mod scheduled;
mod setup;
pub mod snapshot;
pub mod targets;
mod timer;
mod turn_activity;
pub mod unattended;
mod unload;
pub mod usage_limit;
mod work;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::clients::Clients;
use crate::context::{Cx, ReadCx, Reads, Task};
use creso_agents::{AgentHub, LocalSessionId, StoredChat};
use creso_remote::{GitOverviewDto, RemoteCommand, WorkspaceSnapshot};

use crate::agent_panel::account_menu::StoredApiKeyStatus;
use background_follow::BackgroundFollows;
pub(crate) use going_on::OpenQuestion;
pub use going_on::{Waiting, WorkKind};

pub use chat_start::ChatStart;
pub use cli_cache::SharedCliState;
pub use ephemeral::{EphemeralFailure, EphemeralRequest, EphemeralResult};
pub use persistence::ChatFolders;
use persistence::ChatWriter;
use runtime::Restored;
pub use runtime::{StatusCounts, StoreLoadState, WorkspaceAgentRuntime, normalize_workspace_path};
pub use saved::SavedChats;
use saved::Used;
pub use snapshot::{build_workspace_snapshot, hash_workspace_remote_state};
pub use unattended::{TurnEnd, UnattendedChat};
pub use work::AgentWork;

/// Most queued agent events handled per UI-thread turn before yielding to the event loop, so
/// scrolling, dragging, and typing stay responsive under heavy multi-window streaming bursts.
const AGENT_EVENT_BATCH_LIMIT: usize = 64;

/// Brief yield pause inserted between consecutive full event batches so input events and display
/// frames can be serviced on the main thread.
const AGENT_EVENT_BATCH_YIELD: Duration = Duration::from_millis(8);

/// Process-wide singleton managing all open and headless workspace agent runtimes.
pub struct AgentRegistry {
    pub hub: AgentHub,
    pub workspaces: BTreeMap<PathBuf, WorkspaceAgentRuntime>,
    pub session_index: HashMap<LocalSessionId, PathBuf>,
    imports: std::collections::HashMap<PathBuf, std::sync::Arc<futures_util::lock::Mutex<()>>>,
    #[cfg(test)]
    pub(crate) import_locations: Option<crate::external_import::ExternalLocations>,
    persistence: ChatWriter,
    archive_connections: HashMap<LocalSessionId, archive::ArchiveConnection>,
    dormant_seq: u64,
    pump_task: Option<Task<()>>,
    timer_task: Option<Task<()>>,
    usage_limit_timer_task: Option<Task<()>>,
    /// Terminal tabs that follow a background command, waiting for its end.
    background_follows: BackgroundFollows,
    /// What waited when the manager before this one ended and is not loaded yet.
    resuming: Waiting,
    /// Chats without a message that the manager before this one had, until their project is
    /// loaded, and at the end those for the next one.
    empty_chats: Vec<(PathBuf, StoredChat)>,
    /// What phones asked for in projects that are not loaded yet.
    early: Vec<(PathBuf, RemoteCommand)>,
    /// Plans being rejected with a reason.
    plan_rejections: Vec<plan_rejection::PlanRejection>,
    /// A new version waits to take over.
    change_waits: bool,
    /// The program is about to end: nothing begins any more.
    ends: bool,
}

impl std::fmt::Debug for AgentRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AgentRegistry")
            .field("workspace_count", &self.workspaces.len())
            .finish_non_exhaustive()
    }
}

impl AgentRegistry {
    /// Initializes the global [`AgentRegistry`] during app bootstrap and pre-registers any
    /// projects pinned for always-available Remote Companion access.
    pub fn init(cx: &mut Cx<'_>) {
        let hub =
            AgentHub::new().with_global_instructions(creso_core::paths::global_instructions_path());
        Self::init_with(hub, ChatFolders::of_user(), &[], cx);
        cx.pin_projects();
    }

    /// Like [`Self::init`], with the agents of `hub` and the chats in `folders`.
    pub fn init_with(
        hub: AgentHub,
        folders: ChatFolders,
        pinned_projects: &[PathBuf],
        cx: &mut Cx<'_>,
    ) {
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
            imports: std::collections::HashMap::new(),
            #[cfg(test)]
            import_locations: None,
            persistence: ChatWriter::new(folders),
            archive_connections: HashMap::new(),
            dormant_seq: 1_000_000,
            pump_task: Some(pump_task),
            timer_task: None,
            usage_limit_timer_task: None,
            background_follows: BackgroundFollows::default(),
            resuming: Waiting::default(),
            empty_chats: Vec::new(),
            early: Vec::new(),
            plan_rejections: Vec::new(),
            change_waits: false,
            ends: false,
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

    /// Runs `f` on a mutable session inside `cwd`.
    ///
    /// For this crate and for tests. A view calls a function that names the change it makes.
    pub fn with_session_mut<R>(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
        f: impl FnOnce(&mut crate::agent_panel::AgentSessionState) -> R,
    ) -> Option<R> {
        if !cx.has_global::<Self>() {
            return None;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, _| {
            let rt = reg.workspaces.get_mut(&canonical)?;
            let s = rt.session_mut(local_id)?;
            Some(f(s))
        })
    }

    /// Persists a single live session inside `cwd` asynchronously.
    pub fn persist_live_session(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            reg.persist_live_session_inner(&canonical, local_id, cx);
        });
    }

    /// Attaches a desktop window to `cwd` and loads its persisted chats on demand.
    pub fn attach_window(cwd: &Path, window: u64, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        let needs_load = cx.update_global::<Self, _>(|reg, _| {
            let rt = reg.ensure_workspace_mut(&canonical, false);
            rt.attached_windows.insert(window);
            rt.load_state == StoreLoadState::Unloaded
        });
        if needs_load {
            Self::load_workspace_store_async(canonical.clone(), cx);
        }
        Self::ensure_timer_running(cx);
    }

    /// Detaches a desktop window from `cwd` (on project switch or window close).
    ///
    /// Cancels any window-owned ephemeral commit sessions and evicts the workspace runtime only
    /// if it is neither pinned for remote access nor running an active agent turn.
    pub fn detach_window(cwd: &Path, window: u64, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, _| {
            let mut ephemeral_to_close = Vec::new();
            if let Some(rt) = reg.workspaces.get_mut(&canonical) {
                rt.attached_windows.remove(&window);
                for s in &rt.sessions {
                    if s.ephemeral && s.owner_window_id == Some(window) {
                        ephemeral_to_close.push(s.local_id);
                    }
                }
                rt.sessions
                    .retain(|s| !(s.ephemeral && s.owner_window_id == Some(window)));
            }
            for local_id in ephemeral_to_close {
                reg.close_hub_session(local_id);
                reg.session_index.remove(&local_id);
            }
        });
        Self::evict_if_unused(&canonical, cx);
    }

    /// Reconciles the set of projects pinned for always-available Remote Companion access.
    pub fn set_pinned_projects(pinned: &[PathBuf], cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical_set: HashSet<PathBuf> = pinned
            .iter()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| normalize_workspace_path(p))
            .collect();

        let now = cx.time();
        let (to_load, to_evict) = cx.update_global::<Self, _>(|reg, _| {
            let mut to_load = Vec::new();
            let mut to_evict = Vec::new();

            for (path, rt) in &mut reg.workspaces {
                let now_pinned = canonical_set.contains(path);
                rt.pinned_for_remote = now_pinned;
                if rt.should_evict(now) {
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

    /// Loads the saved chats of `canonical_cwd` off the UI thread and hydrates dormant chats.
    pub fn load_workspace_store_async(canonical_cwd: PathBuf, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() || cx.is_moving(&canonical_cwd) {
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
            .load(canonical_cwd.clone(), cx);
        cx.spawn(async move |cx| {
            let Ok(mut loaded) = load.recv().await else {
                return;
            };
            let folder_exists = loaded.folder_exists;

            cx.update(|cx| {
                if !cx.has_global::<Self>() {
                    return;
                }
                let moved = reconnect::leave_vanished_server_profiles(&mut loaded.chats, cx);
                let restored = cx.update_global::<Self, _>(|reg, cx| {
                    let mut next_dormant = reg.dormant_seq;
                    let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                        return Restored::default();
                    };
                    rt.root_dir_exists = folder_exists;
                    let empty = &mut reg.empty_chats;
                    let empty = empty.extract_if(.., |(project, _)| *project == canonical_cwd);
                    let empty = empty.map(|(_, chat)| chat).collect();
                    let restored = rt.take_loaded(loaded, empty, || {
                        let id = next_dormant;
                        next_dormant = next_dormant.saturating_add(1);
                        id
                    });
                    let moved = rt
                        .sessions
                        .iter()
                        .filter(|chat| moved.contains(&chat.chat_id));
                    let moved: Vec<_> = moved.map(|chat| chat.local_id).collect();
                    tracing::info!(
                        cwd = %canonical_cwd.display(),
                        chats = rt.sessions.len(),
                        queued = rt.queued_prompt_count(),
                        resuming_chats = restored.resuming.len(),
                        "Restored agent chat queues"
                    );
                    reg.dormant_seq = next_dormant;
                    for id in &restored.added {
                        reg.session_index.insert(*id, canonical_cwd.clone());
                    }
                    reg.number_open_chats(&canonical_cwd, &restored.changed, cx);
                    for id in restored.changed.iter().chain(&moved) {
                        reg.save_chat(&canonical_cwd, *id, Used::Before, cx);
                    }
                    restored
                });
                let (newly_added_ids, resume_queues) = (restored.added, restored.resuming);
                if !newly_added_ids.is_empty() {
                    // Restored chats show their provider's install state.
                    SharedCliState::ensure_detected(cx);
                }
                Self::resume_project(&canonical_cwd, cx);
                Self::seed_cached_quota_for_sessions(&canonical_cwd, &newly_added_ids, cx);
                if folder_exists {
                    for local_id in resume_queues {
                        Self::start_prompt_queue(&canonical_cwd, local_id, cx);
                    }
                } else {
                    Self::wait_for_folder(canonical_cwd.clone(), resume_queues, cx);
                }
                // Restored planned messages need the registry timer to send on time.
                Self::ensure_timer_running(cx);
                Self::handle_early_commands(&canonical_cwd, cx);
                Self::evict_if_unused(&canonical_cwd, cx);
            });
        })
        .detach();
    }

    /// Computes a zero-allocation fingerprint of all Remote Companion-visible workspace state so
    /// periodic sync ticks skip building and cloning snapshots whenever nothing changed.
    pub fn remote_sync_fingerprint(
        open_window_git: &BTreeMap<PathBuf, GitOverviewDto>,
        has_connected_clients: bool,
        cx: &ReadCx<'_>,
    ) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        has_connected_clients.hash(&mut hasher);
        if !cx.has_global::<Self>() {
            return hasher.finish();
        }
        let default_profiles = creso_agents::AgentProfilesConfig::default();
        let profiles = cx.profiles().unwrap_or(&default_profiles);
        let default_cli = BTreeMap::new();
        let cli_statuses = cx
            .try_global::<SharedCliState>()
            .map_or(&default_cli, |g| &g.cli_statuses);

        let api_key_stored = StoredApiKeyStatus::get(cx);
        let now = cx.time();
        let reg = cx.global::<Self>();
        for (path, rt) in &reg.workspaces {
            if !rt.listed_in_companion(now) {
                continue;
            }
            hash_workspace_remote_state(
                rt,
                snapshot::SwitchContext {
                    profiles,
                    cli_statuses,
                    api_key_stored,
                    now,
                },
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
    pub fn build_remote_snapshots(
        open_window_git: &BTreeMap<PathBuf, GitOverviewDto>,
        has_connected_clients: bool,
        cx: &mut Cx<'_>,
    ) -> BTreeMap<String, WorkspaceSnapshot> {
        if !cx.has_global::<Self>() {
            return BTreeMap::new();
        }
        let profiles = cx.profiles().cloned().unwrap_or_default();
        let cli_statuses = cx
            .try_global::<SharedCliState>()
            .map_or_default(|g| g.cli_statuses.clone());

        let api_key_stored = StoredApiKeyStatus::get(cx);
        let now = cx.time();
        let context = snapshot::SwitchContext {
            profiles: &profiles,
            cli_statuses: &cli_statuses,
            api_key_stored,
            now,
        };
        let shown = cx.global::<Self>().workspaces.keys();
        let no_editor_shows: BTreeSet<PathBuf> = shown
            .filter(|path| Self::no_editor_shows(path, cx))
            .cloned()
            .collect();
        let (snapshots, headless_git_needed) = cx.update_global::<Self, _>(|reg, _| {
            let mut snapshots = BTreeMap::new();
            let mut headless_git_needed = Vec::new();

            for (path, rt) in &mut reg.workspaces {
                if !rt.listed_in_companion(now) {
                    continue;
                }
                let live_git = open_window_git.get(path);
                if live_git.is_none()
                    && (!rt.is_window_open() || no_editor_shows.contains(path))
                    && has_connected_clients
                    && rt.git_cache.is_none()
                    && !rt.git_refreshing
                {
                    headless_git_needed.push(path.clone());
                }
                let snap = build_workspace_snapshot(rt, context, live_git);
                snapshots.insert(rt.workspace_id.clone(), snap);
            }
            (snapshots, headless_git_needed)
        });

        for path in headless_git_needed {
            Self::refresh_headless_git_async(path, cx);
        }

        snapshots
    }

    /// A terminal may show the project, but it does not know the Git state.
    fn no_editor_shows(project: &Path, cx: &ReadCx<'_>) -> bool {
        Reads::<Clients>::try_state(cx).is_some_and(|clients| clients.showing(project).is_none())
    }

    /// Broadcasts `codex_network_access` changes to all live sessions in the hub.
    pub fn set_codex_network_access_all(enabled: bool, cx: &ReadCx<'_>) {
        if cx.has_global::<Self>() {
            cx.global::<Self>()
                .hub
                .set_codex_network_access_all(enabled);
        }
    }

    /// Flushes all workspace chat stores synchronously and stops every agent subprocess during
    /// application quit (`⌘Q`).
    pub fn shutdown_all(cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, cx| {
            let paths: Vec<PathBuf> = reg.workspaces.keys().cloned().collect();
            for path in paths {
                if let Some(rt) = reg.workspaces.get(&path) {
                    tracing::info!(
                        cwd = %path.display(),
                        chats = rt.sessions.len(),
                        queued = rt.queued_prompt_count(),
                        "Saving agent chats before quit"
                    );
                }
                if let Some(rt) = reg.workspaces.get_mut(&path) {
                    for session in &mut rt.sessions {
                        session.settle_for_end();
                    }
                }
                reg.save_all(&path, cx);
            }
            reg.persistence.flush();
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
    pub fn evict_if_unused(canonical_cwd: &Path, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        Self::schedule_wakeup_eviction_recheck(canonical_cwd, cx);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(runtime) = reg.workspaces.get(canonical_cwd) else {
                return;
            };
            if !runtime.should_evict(cx.time()) {
                return;
            }
            reg.remove_workspace(canonical_cwd, cx);
        });
    }

    pub(super) fn persist_live_session_inner(
        &mut self,
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &ReadCx<'_>,
    ) {
        self.save_chat(canonical_cwd, local_id, Used::Now, cx);
    }

    /// Saves a chat whose agent writes now and then, so that a crash loses little.
    pub(super) fn persist_live_session_throttled(
        &mut self,
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &ReadCx<'_>,
    ) {
        let session = self.workspaces.get(canonical_cwd);
        let session = session.and_then(|runtime| runtime.session(local_id));
        let is_due = session.is_some_and(|session| {
            self.persistence
                .is_checkpoint_due(canonical_cwd, &session.chat_id, cx.now())
        });
        if is_due {
            self.save_chat(canonical_cwd, local_id, Used::Now, cx);
        }
    }
}
