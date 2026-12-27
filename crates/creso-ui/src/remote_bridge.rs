//! Process-wide GPUI service managing the optional CresoEdit Remote Companion server and
//! synchronizing all open and pinned workspace runtimes with connected mobile clients.

mod host_theme;
mod lifecycle;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use creso_core::RemoteAccessConfig;
use creso_remote::{
    ActivePairing, PairedDeviceInfo, QrMatrix, RemoteBridge, RemoteCommand, RemoteServerConfig,
    RemoteServerStatus, WorkspaceSnapshot, build_pairing_url,
};
use gpui_kit::{AnyWindowHandle, App, BorrowAppContext, Global, Task, WeakEntity};
use tracing::{info, warn};

use crate::agent_registry::AgentRegistry;
use crate::app_state::AppState;
use crate::keep_awake::KeepAwake;
use crate::workspace::CresoWorkspace;
use lifecycle::{ServerLifecycleCmd, ServerLifecycleEvent, spawn_lifecycle_worker};

/// Snapshot sync cadence while remote server is running and at least one client is connected.
const ACTIVE_SYNC_INTERVAL: Duration = Duration::from_millis(200);

/// Slower snapshot sync cadence while server is running with zero connected clients.
const IDLE_SYNC_INTERVAL: Duration = Duration::from_secs(5);

/// Application-wide service coordinating the background `creso-remote` HTTP/WebSocket server.
pub(crate) struct RemoteService {
    bridge: RemoteBridge,
    /// Whether a server instance for the current generation is running and syncing.
    running: bool,
    /// Monotonic counter bumped on every start/stop/shutdown so stale background transitions are
    /// ignored.
    generation: Arc<AtomicU64>,
    active_config: RemoteAccessConfig,
    last_sync_fingerprint: Option<u64>,
    /// What the Creso Pilot overview last sent per project was built from.
    pilot_sent: HashMap<PathBuf, crate::pilot::remote::PilotSyncKey>,
    /// What the routines last sent per project were built from.
    routines_sent: crate::routines::remote::RoutinesSent,
    sync_writer: async_channel::Sender<BTreeMap<String, WorkspaceSnapshot>>,
    lifecycle_tx: Option<async_channel::Sender<ServerLifecycleCmd>>,
    lifecycle_event_task: Option<Task<()>>,
    sync_task: Option<Task<()>>,
    command_task: Option<Task<()>>,
    retry_task: Option<Task<()>>,
}

impl Global for RemoteService {}

fn spawn_remote_snapshot_writer(
    bridge: RemoteBridge,
    cx: &App,
) -> async_channel::Sender<BTreeMap<String, WorkspaceSnapshot>> {
    let (tx, rx) = async_channel::unbounded::<BTreeMap<String, WorkspaceSnapshot>>();
    cx.background_executor()
        .spawn(async move {
            while let Ok(mut latest) = rx.recv().await {
                while let Ok(next) = rx.try_recv() {
                    latest = next;
                }
                bridge.sync_workspaces(latest);
            }
        })
        .detach();
    tx
}

impl RemoteService {
    /// Initializes the global [`RemoteService`] during app bootstrap and starts the server if
    /// `config.enabled` is `true`.
    pub(crate) fn init(config: &RemoteAccessConfig, cx: &mut App) {
        let bridge = RemoteBridge::with_default_store(config.allow_approvals);
        let sync_writer = spawn_remote_snapshot_writer(bridge.clone(), cx);
        cx.set_global(Self {
            bridge,
            running: false,
            generation: Arc::new(AtomicU64::new(0)),
            active_config: RemoteAccessConfig::default(),
            last_sync_fingerprint: None,
            pilot_sent: HashMap::new(),
            routines_sent: HashMap::new(),
            sync_writer,
            lifecycle_tx: None,
            lifecycle_event_task: None,
            sync_task: None,
            command_task: None,
            retry_task: None,
        });
        Self::apply_config(config, cx);
    }

    /// Mirrors the Planned messages setting (Settings → Agents) to the companion server.
    pub(crate) fn set_planned_messages_enabled(enabled: bool, cx: &App) {
        if let Some(svc) = cx.try_global::<Self>() {
            svc.bridge.set_planned_messages_enabled(enabled);
        }
    }

    /// Mirrors the Read replies aloud setting (Settings → Speech) to the companion server.
    pub(crate) fn set_read_aloud_enabled(enabled: bool, cx: &App) {
        if let Some(svc) = cx.try_global::<Self>() {
            svc.bridge.set_read_aloud_enabled(enabled);
        }
    }

    /// Forces a clean stop and restart using the current active configuration.
    pub(crate) fn restart(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cfg = cx.global::<Self>().active_config.clone();
        Self::start_or_stop_server(&cfg, true, cx);
    }

    /// Reconciles the running server and pinned remote projects with `config`.
    ///
    /// Changing `pinned_projects` updates [`AgentRegistry`] and broadcasts workspace snapshots
    /// without restarting the HTTP/WebSocket server or dropping connected mobile clients.
    pub(crate) fn apply_config(config: &RemoteAccessConfig, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let mut normalized = config.clone();
        normalized.sanitize();

        let (needs_restart, pins_changed, prev_enabled) = cx.update_global::<Self, _>(|svc, _| {
            svc.bridge.set_allow_approvals(normalized.allow_approvals);
            let server_changed = svc.active_config.enabled != normalized.enabled
                || svc.active_config.bind_mode != normalized.bind_mode
                || svc.active_config.port != normalized.port
                || svc.active_config.public_url != normalized.public_url;
            let pins_changed = svc.active_config.pinned_projects != normalized.pinned_projects;
            let prev_enabled = svc.active_config.enabled;
            svc.active_config = normalized.clone();
            (server_changed, pins_changed, prev_enabled)
        });

        AgentRegistry::set_pinned_projects(&normalized.pinned_projects, cx);

        if needs_restart {
            Self::start_or_stop_server(&normalized, prev_enabled, cx);
        } else if pins_changed {
            sync_all_workspaces_now(cx);
            Self::notify_all_windows(cx);
        }
    }

    fn start_or_stop_server(normalized: &RemoteAccessConfig, prev_enabled: bool, cx: &mut App) {
        if !normalized.enabled {
            let _ = Self::stop_server(None, cx);
            if prev_enabled {
                info!("Remote companion disabled by user settings");
            }
            Self::notify_all_windows(cx);
            return;
        }

        // Paired clients list the installed providers.
        crate::agent_registry::SharedCliState::ensure_detected(cx);
        let generation = Self::begin_transition(cx);
        let server_cfg = RemoteServerConfig {
            bind_addr: normalized.bind_mode.bind_addr().to_owned(),
            port: normalized.port,
            public_url: normalized.normalized_public_url(),
        };
        let tx = Self::ensure_lifecycle_worker(cx);
        if tx
            .try_send(ServerLifecycleCmd::Start {
                generation,
                config: server_cfg,
                attempt: 0,
            })
            .is_err()
        {
            warn!("Remote lifecycle worker stopped");
        }
        Self::notify_all_windows(cx);
    }

    fn ensure_lifecycle_worker(cx: &mut App) -> async_channel::Sender<ServerLifecycleCmd> {
        if let Some(tx) = cx.global::<Self>().lifecycle_tx.clone() {
            return tx;
        }
        let (bridge, generation) = {
            let svc = cx.global::<Self>();
            (svc.bridge.clone(), svc.generation.clone())
        };
        let (cmd_tx, event_rx) = spawn_lifecycle_worker(bridge, generation, cx);
        let event_task = spawn_lifecycle_event_loop(event_rx, cx);
        cx.update_global::<Self, _>(|svc, _| {
            svc.lifecycle_tx = Some(cmd_tx.clone());
            svc.lifecycle_event_task = Some(event_task);
        });
        cmd_tx
    }

    fn handle_server_started(generation: u64, cx: &mut App) {
        let (is_current, bridge) = {
            let svc = cx.global::<Self>();
            (
                svc.generation.load(Ordering::Acquire) == generation && svc.active_config.enabled,
                svc.bridge.clone(),
            )
        };
        if !is_current {
            return;
        }
        let sync_task = spawn_sync_loop(cx);
        let command_task = spawn_command_loop(&bridge, cx);
        cx.update_global::<Self, _>(|svc, _| {
            svc.running = true;
            svc.last_sync_fingerprint = None;
            svc.pilot_sent.clear();
            svc.sync_task = Some(sync_task);
            svc.command_task = Some(command_task);
            svc.retry_task = None;
        });
        KeepAwake::set_companion_serving(true, cx);
        sync_all_workspaces_if_needed(true, cx);
        Self::sync_themes(cx);
        Self::notify_all_windows(cx);
    }

    /// Notifies the windows of a standby or failed start and schedules the retry it asks for.
    fn handle_server_waiting(
        generation: u64,
        config: RemoteServerConfig,
        attempt: usize,
        retry_after: Option<Duration>,
        cx: &mut App,
    ) {
        if !Self::is_current(generation, cx) {
            return;
        }
        let retry =
            retry_after.map(|delay| spawn_bind_retry(generation, config, attempt, delay, cx));
        cx.update_global::<Self, _>(|svc, _| {
            svc.retry_task = retry;
        });
        Self::notify_all_windows(cx);
    }

    /// The process serving the port released it: try to take it over right away.
    fn handle_server_released(
        generation: u64,
        config: RemoteServerConfig,
        attempt: usize,
        cx: &App,
    ) {
        if Self::is_current(generation, cx) {
            send_start(generation, config, attempt, cx);
        }
    }

    fn is_current(generation: u64, cx: &App) -> bool {
        let svc = cx.global::<Self>();
        svc.generation.load(Ordering::Acquire) == generation && svc.active_config.enabled
    }

    /// Signals the background server to shut down asynchronously during app quit.
    ///
    /// Returns a channel that closes once the server thread has exited, or `None` if no server
    /// was ever started.
    pub(crate) fn shutdown(cx: &mut App) -> Option<async_channel::Receiver<()>> {
        if !cx.has_global::<Self>() {
            return None;
        }
        cx.update_global::<Self, _>(|svc, _| {
            svc.active_config.enabled = false;
        });
        let (done_tx, done_rx) = async_channel::bounded::<()>(1);
        let sent = Self::stop_server(Some(done_tx), cx);
        // Drop the foreground event loop now; GPUI forbids spawning UI tasks after `on_app_quit`.
        let event_task = cx.update_global::<Self, _>(|svc, _| svc.lifecycle_event_task.take());
        drop(event_task);
        sent.then_some(done_rx)
    }

    /// Current runtime status of the remote server.
    pub(crate) fn status(cx: &App) -> RemoteServerStatus {
        if !cx.has_global::<Self>() {
            return RemoteServerStatus::Stopped;
        }
        cx.global::<Self>().bridge.server_status()
    }

    /// Lists paired devices for display in Settings.
    pub(crate) fn list_devices(cx: &App) -> Vec<PairedDeviceInfo> {
        if !cx.has_global::<Self>() {
            return Vec::new();
        }
        cx.global::<Self>().bridge.list_devices()
    }

    /// Starts a new one-time pairing challenge and returns it alongside its QR code payload.
    pub(crate) fn start_pairing(cx: &mut App) -> Result<(ActivePairing, String, QrMatrix), String> {
        if !cx.has_global::<Self>() {
            return Err(String::from(tr!(
                "remote.remote_bridge.remote_service_unavailable"
            )));
        }
        let (bridge, access_url) = {
            let svc = cx.global::<Self>();
            let RemoteServerStatus::Running { access_url, .. } = svc.bridge.server_status() else {
                return Err(String::from(tr!(
                    "remote.remote_bridge.enable_remote_companion_before_pairing"
                )));
            };
            (svc.bridge.clone(), access_url)
        };
        let pairing = bridge.start_pairing().map_err(|err| err.to_string())?;
        let pairing_url = build_pairing_url(&access_url, &pairing.code);
        let qr = QrMatrix::encode(&pairing_url).map_err(|err| err.to_string())?;
        sync_all_workspaces_if_needed(true, cx);
        Self::notify_all_windows(cx);
        Ok((pairing, pairing_url, qr))
    }

    /// Returns the currently active pairing challenge + QR code if unexpired.
    pub(crate) fn active_pairing_display(cx: &App) -> Option<(ActivePairing, String, QrMatrix)> {
        if !cx.has_global::<Self>() {
            return None;
        }
        let svc = cx.global::<Self>();
        let RemoteServerStatus::Running { access_url, .. } = svc.bridge.server_status() else {
            return None;
        };
        let pairing = svc.bridge.active_pairing()?;
        let pairing_url = build_pairing_url(&access_url, &pairing.code);
        let qr = QrMatrix::encode(&pairing_url).ok()?;
        Some((pairing, pairing_url, qr))
    }

    /// Cancels any active pairing challenge.
    pub(crate) fn cancel_pairing(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.global::<Self>().bridge.cancel_pairing();
        Self::notify_all_windows(cx);
    }

    /// Revokes one paired device by ID.
    pub(crate) fn revoke_device(device_id: &str, cx: &mut App) {
        // The serving process keeps its own device list; revoking here would not reach it.
        if !cx.has_global::<Self>() || Self::status(cx) == RemoteServerStatus::Standby {
            return;
        }
        cx.global::<Self>().bridge.revoke_device(device_id);
        Self::notify_all_windows(cx);
    }

    /// Revokes all paired devices.
    pub(crate) fn revoke_all_devices(cx: &mut App) {
        // The serving process keeps its own device list; revoking here would not reach it.
        if !cx.has_global::<Self>() || Self::status(cx) == RemoteServerStatus::Standby {
            return;
        }
        cx.global::<Self>().bridge.revoke_all_devices();
        Self::notify_all_windows(cx);
    }

    fn begin_transition(cx: &mut App) -> u64 {
        let (generation, sync_task, command_task, retry_task) =
            cx.update_global::<Self, _>(|svc, _| {
                let generation = svc.generation.fetch_add(1, Ordering::AcqRel) + 1;
                svc.running = false;
                svc.bridge.cancel_pairing();
                svc.bridge.clear_workspaces();
                svc.bridge.set_server_status(RemoteServerStatus::Stopped);
                svc.last_sync_fingerprint = None;
                svc.pilot_sent.clear();
                (
                    generation,
                    svc.sync_task.take(),
                    svc.command_task.take(),
                    svc.retry_task.take(),
                )
            });
        KeepAwake::set_companion_serving(false, cx);
        crate::live_call::end_call(cx);
        drop(retry_task);
        drop(sync_task);
        drop(command_task);
        generation
    }

    fn stop_server(done_tx: Option<async_channel::Sender<()>>, cx: &mut App) -> bool {
        let _ = Self::begin_transition(cx);
        let Some(tx) = cx.global::<Self>().lifecycle_tx.clone() else {
            return false;
        };
        tx.try_send(ServerLifecycleCmd::Stop { done_tx }).is_ok()
    }

    fn notify_all_windows(cx: &mut App) {
        if !cx.has_global::<AppState>() {
            return;
        }
        let windows: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
            .global::<AppState>()
            .windows
            .iter()
            .map(|tracked| (tracked.handle, tracked.workspace.clone()))
            .collect();
        for (handle, weak_ws) in windows {
            let _ = handle.update(cx, |_, _, cx| {
                if let Some(ws) = weak_ws.upgrade() {
                    ws.update(cx, |_, cx| cx.notify());
                }
            });
        }
    }
}

fn spawn_lifecycle_event_loop(
    event_rx: async_channel::Receiver<ServerLifecycleEvent>,
    cx: &App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(event) = event_rx.recv().await {
            cx.update(|cx| {
                if !cx.has_global::<RemoteService>() {
                    return;
                }
                match event {
                    ServerLifecycleEvent::Started { generation } => {
                        RemoteService::handle_server_started(generation, cx);
                    }
                    ServerLifecycleEvent::Released {
                        generation,
                        config,
                        attempt,
                    } => {
                        RemoteService::handle_server_released(generation, config, attempt, cx);
                    }
                    ServerLifecycleEvent::Standby {
                        generation,
                        config,
                        attempt,
                        retry_after,
                    }
                    | ServerLifecycleEvent::Failed {
                        generation,
                        config,
                        attempt,
                        retry_after,
                    } => {
                        RemoteService::handle_server_waiting(
                            generation,
                            config,
                            attempt + 1,
                            retry_after,
                            cx,
                        );
                    }
                }
            });
        }
    })
}

/// Starts the server again after `delay` while `generation` is current and not running.
fn spawn_bind_retry(
    generation: u64,
    server_cfg: RemoteServerConfig,
    next_attempt: usize,
    delay: Duration,
    cx: &App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|cx| {
            if cx.has_global::<RemoteService>() {
                send_start(generation, server_cfg, next_attempt, cx);
            }
        });
    })
}

/// Asks the lifecycle worker to start the server if `generation` is current and not running.
fn send_start(generation: u64, config: RemoteServerConfig, attempt: usize, cx: &App) {
    let tx = {
        let svc = cx.global::<RemoteService>();
        let still_current = svc.generation.load(Ordering::Acquire) == generation
            && svc.active_config.enabled
            && !svc.running;
        if !still_current {
            return;
        }
        svc.lifecycle_tx.clone()
    };
    if let Some(tx) = tx {
        let _ = tx.try_send(ServerLifecycleCmd::Start {
            generation,
            config,
            attempt,
        });
    }
}

fn spawn_sync_loop(cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        loop {
            let delay = cx.update(|cx| {
                if !cx.has_global::<RemoteService>() {
                    return None;
                }
                let (clients, has_pairing, has_devices) = {
                    let svc = cx.global::<RemoteService>();
                    if !svc.running {
                        return None;
                    }
                    (
                        svc.bridge.connected_clients(),
                        svc.bridge.active_pairing().is_some(),
                        svc.bridge.has_paired_devices(),
                    )
                };
                if clients == 0 && !has_pairing && !has_devices {
                    cx.update_global::<RemoteService, _>(|svc, _| {
                        svc.bridge.clear_workspaces();
                        svc.last_sync_fingerprint = None;
                        svc.pilot_sent.clear();
                    });
                    return Some(IDLE_SYNC_INTERVAL);
                }
                sync_all_workspaces_if_needed(false, cx);
                if has_pairing {
                    RemoteService::notify_all_windows(cx);
                }
                if clients > 0 || has_pairing {
                    Some(ACTIVE_SYNC_INTERVAL)
                } else {
                    Some(IDLE_SYNC_INTERVAL)
                }
            });

            let Some(delay) = delay else {
                break;
            };
            cx.background_executor().timer(delay).await;
        }
    })
}

fn spawn_command_loop(bridge: &RemoteBridge, cx: &App) -> Task<()> {
    let rx = bridge.command_receiver();
    cx.spawn(async move |cx| {
        while let Ok(cmd) = rx.recv().await {
            cx.update(|cx| {
                dispatch_remote_command(cmd, cx);
                sync_all_workspaces_if_needed(true, cx);
            });
        }
    })
}

fn sync_all_workspaces_now(cx: &mut App) {
    sync_all_workspaces_if_needed(true, cx);
}

fn collect_open_window_git(cx: &mut App) -> HashMap<PathBuf, Arc<creso_git::RepoSummary>> {
    let mut open_window_git: HashMap<PathBuf, Arc<creso_git::RepoSummary>> = HashMap::new();
    if cx.has_global::<AppState>() {
        let tracked: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
            .global::<AppState>()
            .windows
            .iter()
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        for (handle, weak_ws) in tracked {
            let entry = handle
                .update(cx, |_, _, cx| {
                    weak_ws.upgrade().and_then(|entity| {
                        let ws = entity.read(cx);
                        ws.git
                            .summary
                            .as_ref()
                            .map(|summary| (ws.bound_agent_cwd(cx), summary.clone()))
                    })
                })
                .ok()
                .flatten();
            if let Some((cwd, summary)) = entry {
                open_window_git.insert(cwd, summary);
            }
        }
    }
    open_window_git
}

pub(crate) fn sync_all_workspaces_if_needed(force: bool, cx: &mut App) {
    if !cx.has_global::<RemoteService>() || !cx.has_global::<AgentRegistry>() {
        return;
    }

    let (has_clients, has_pairing, has_devices, prev_fp) = {
        let svc = cx.global::<RemoteService>();
        (
            svc.bridge.connected_clients() > 0,
            svc.bridge.active_pairing().is_some(),
            svc.bridge.has_paired_devices(),
            svc.last_sync_fingerprint,
        )
    };

    if !has_clients && !has_pairing && !has_devices {
        cx.update_global::<RemoteService, _>(|svc, _| {
            svc.bridge.clear_workspaces();
            svc.last_sync_fingerprint = None;
            svc.pilot_sent.clear();
            svc.routines_sent.clear();
        });
        return;
    }

    if has_clients {
        crate::pilot::remote::ensure_projects(cx);
    }
    if crate::pilot::remote::needs_sync(&cx.global::<RemoteService>().pilot_sent, cx) {
        cx.update_global::<RemoteService, _>(|svc, cx| {
            let bridge = svc.bridge.clone();
            crate::pilot::remote::sync_pilots(&bridge, &mut svc.pilot_sent, cx);
        });
    }
    if crate::routines::remote::needs_sync(&cx.global::<RemoteService>().routines_sent, cx) {
        cx.update_global::<RemoteService, _>(|svc, cx| {
            let bridge = svc.bridge.clone();
            crate::routines::remote::sync(&bridge, &mut svc.routines_sent, cx);
        });
    }

    let open_window_git = collect_open_window_git(cx);
    let next_fp = AgentRegistry::remote_sync_fingerprint(&open_window_git, has_clients, cx);
    if !force && prev_fp == Some(next_fp) {
        return;
    }

    let snapshots = AgentRegistry::build_remote_snapshots(&open_window_git, has_clients, cx);

    cx.update_global::<RemoteService, _>(|svc, _| {
        svc.last_sync_fingerprint = Some(next_fp);
        if svc.sync_writer.try_send(snapshots).is_err() {
            warn!("Remote snapshot sync worker stopped");
        }
    });
}

fn dispatch_remote_command(cmd: RemoteCommand, cx: &mut App) {
    match cmd {
        RemoteCommand::OpenLiveCall(caller) => {
            let bridge = cx.global::<RemoteService>().bridge.clone();
            crate::live_call::open(caller, bridge, cx);
        }
        RemoteCommand::ReadAloud(caller) => crate::read_aloud::on_phone(caller, cx),
        RemoteCommand::LiveProject { change, reply } => {
            crate::live_call::change_project(change, reply, cx);
        }
        cmd => AgentRegistry::handle_remote_command(cmd, cx),
    }
}
