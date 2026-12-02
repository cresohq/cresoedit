//! Process-wide GPUI service managing the optional CresoEdit Remote Companion server and
//! synchronizing all open workspace windows with connected mobile clients.

use std::collections::BTreeMap;
use std::time::Duration;

use creso_core::RemoteAccessConfig;
use creso_remote::{
    ActivePairing, PairedDeviceInfo, QrMatrix, RemoteBridge, RemoteCommand, RemoteServerConfig,
    RemoteServerHandle, RemoteServerStatus, WorkspaceSnapshot, build_pairing_url,
};
use gpui_kit::{AnyWindowHandle, App, BorrowAppContext, Global, Task, WeakEntity, WindowId};
use tracing::{info, warn};

use crate::app_state::{AppState, SharedAgentProfiles};
use crate::workspace::CresoWorkspace;

/// Snapshot sync cadence while remote server is running and at least one client is connected.
const ACTIVE_SYNC_INTERVAL: Duration = Duration::from_millis(200);

/// Slower snapshot sync cadence while server is running with zero connected clients.
const IDLE_SYNC_INTERVAL: Duration = Duration::from_millis(1_500);

/// Retry interval when initial port bind hits `AddrInUse` during a quick app restart.
const BIND_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Maximum number of automatic bind retries after an `AddrInUse` error.
const MAX_BIND_RETRIES: usize = 3;

/// Application-wide service coordinating the background `creso-remote` HTTP/WebSocket server.
pub(crate) struct RemoteService {
    bridge: RemoteBridge,
    server: Option<RemoteServerHandle>,
    active_config: RemoteAccessConfig,
    sync_task: Option<Task<()>>,
    command_task: Option<Task<()>>,
    retry_task: Option<Task<()>>,
}

impl Global for RemoteService {}

impl RemoteService {
    /// Initializes the global [`RemoteService`] during app bootstrap and starts the server if
    /// `config.enabled` is `true`.
    pub(crate) fn init(config: &RemoteAccessConfig, cx: &mut App) {
        let bridge = RemoteBridge::with_default_store(config.allow_approvals);
        cx.set_global(Self {
            bridge,
            server: None,
            active_config: RemoteAccessConfig::default(),
            sync_task: None,
            command_task: None,
            retry_task: None,
        });
        Self::apply_config(config, cx);
    }

    /// Forces a clean stop and restart using the current active configuration.
    pub(crate) fn restart(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cfg = cx.global::<Self>().active_config.clone();
        Self::start_or_stop_server(&cfg, true, cx);
    }

    /// Reconciles the running server with `config` (start, stop, or restart if bind/port/url
    /// changed).
    pub(crate) fn apply_config(config: &RemoteAccessConfig, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let mut normalized = config.clone();
        normalized.sanitize();

        let (needs_restart, prev_enabled) = cx.update_global::<Self, _>(|svc, _| {
            svc.bridge.set_allow_approvals(normalized.allow_approvals);
            let server_changed = svc.active_config.enabled != normalized.enabled
                || svc.active_config.bind_mode != normalized.bind_mode
                || svc.active_config.port != normalized.port
                || svc.active_config.public_url != normalized.public_url;
            let prev_enabled = svc.active_config.enabled;
            svc.active_config = normalized.clone();
            (server_changed, prev_enabled)
        });

        if !needs_restart {
            return;
        }

        Self::start_or_stop_server(&normalized, prev_enabled, cx);
    }

    fn start_or_stop_server(normalized: &RemoteAccessConfig, prev_enabled: bool, cx: &mut App) {
        // Stop existing server & tasks first so the port is released cleanly before rebinding.
        Self::stop_server(cx);

        if !normalized.enabled {
            if prev_enabled {
                info!("Remote companion disabled by user settings");
            }
            Self::notify_all_windows(cx);
            return;
        }

        let bridge = cx.global::<Self>().bridge.clone();
        let server_cfg = RemoteServerConfig {
            bind_addr: normalized.bind_mode.bind_addr().to_owned(),
            port: normalized.port,
            public_url: normalized.normalized_public_url(),
        };

        if let Err(err) = Self::try_start_once(&server_cfg, &bridge, cx) {
            warn!(?err, "Could not start remote companion server");
            bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
            if is_addr_in_use(&err) {
                let retry = spawn_bind_retry(server_cfg, bridge, cx);
                cx.update_global::<Self, _>(|svc, _| {
                    svc.retry_task = Some(retry);
                });
            }
        }
        Self::notify_all_windows(cx);
    }

    fn try_start_once(
        server_cfg: &RemoteServerConfig,
        bridge: &RemoteBridge,
        cx: &mut App,
    ) -> Result<(), creso_remote::RemoteError> {
        let handle = RemoteServerHandle::start(server_cfg, bridge.clone())?;
        let sync_task = spawn_sync_loop(cx);
        let command_task = spawn_command_loop(bridge, cx);
        cx.update_global::<Self, _>(|svc, _| {
            svc.server = Some(handle);
            svc.sync_task = Some(sync_task);
            svc.command_task = Some(command_task);
            svc.retry_task = None;
        });
        sync_all_workspaces_now(cx);
        Ok(())
    }

    /// Gracefully shuts down the background server during app quit.
    pub(crate) fn shutdown(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        Self::stop_server(cx);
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
            return Err(String::from("Remote service unavailable"));
        }
        let (bridge, access_url) = {
            let svc = cx.global::<Self>();
            let RemoteServerStatus::Running { access_url, .. } = svc.bridge.server_status() else {
                return Err(String::from("Enable Remote Companion before pairing"));
            };
            (svc.bridge.clone(), access_url)
        };
        let pairing = bridge.start_pairing().map_err(|err| err.to_string())?;
        let pairing_url = build_pairing_url(&access_url, &pairing.code);
        let qr = QrMatrix::encode(&pairing_url).map_err(|err| err.to_string())?;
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
        if !cx.has_global::<Self>() {
            return;
        }
        cx.global::<Self>().bridge.revoke_device(device_id);
        Self::notify_all_windows(cx);
    }

    /// Revokes all paired devices.
    pub(crate) fn revoke_all_devices(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.global::<Self>().bridge.revoke_all_devices();
        Self::notify_all_windows(cx);
    }

    fn stop_server(cx: &mut App) {
        let (server, sync_task, command_task, retry_task) =
            cx.update_global::<Self, _>(|svc, _| {
                svc.bridge.cancel_pairing();
                (
                    svc.server.take(),
                    svc.sync_task.take(),
                    svc.command_task.take(),
                    svc.retry_task.take(),
                )
            });
        drop(retry_task);
        drop(sync_task);
        drop(command_task);
        if let Some(handle) = server {
            handle.stop();
        }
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

fn is_addr_in_use(err: &creso_remote::RemoteError) -> bool {
    matches!(
        err,
        creso_remote::RemoteError::Bind { source, .. }
            if source.kind() == std::io::ErrorKind::AddrInUse
    )
}

fn spawn_bind_retry(server_cfg: RemoteServerConfig, bridge: RemoteBridge, cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        for _ in 0..MAX_BIND_RETRIES {
            cx.background_executor().timer(BIND_RETRY_DELAY).await;
            let done = cx.update(|cx| {
                if !cx.has_global::<RemoteService>() {
                    return true;
                }
                let enabled = cx.global::<RemoteService>().active_config.enabled;
                if !enabled || cx.global::<RemoteService>().server.is_some() {
                    return true;
                }
                match RemoteService::try_start_once(&server_cfg, &bridge, cx) {
                    Ok(()) => {
                        RemoteService::notify_all_windows(cx);
                        true
                    }
                    Err(err) => {
                        bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
                        RemoteService::notify_all_windows(cx);
                        !is_addr_in_use(&err)
                    }
                }
            });
            if done {
                break;
            }
        }
    })
}

/// Deterministic workspace identifier for an open CresoEdit window.
pub(crate) fn workspace_id_for_window(window_id: WindowId) -> String {
    format!("w-{}", window_id.as_u64())
}

fn spawn_sync_loop(cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        loop {
            let delay = cx.update(|cx| {
                if !cx.has_global::<RemoteService>() {
                    return None;
                }
                let svc = cx.global::<RemoteService>();
                svc.server.as_ref()?;
                let clients = svc.bridge.connected_clients();
                let has_pairing = svc.bridge.active_pairing().is_some();
                sync_all_workspaces_now(cx);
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
                sync_all_workspaces_now(cx);
            });
        }
    })
}

fn sync_all_workspaces_now(cx: &mut App) {
    if !cx.has_global::<AppState>() || !cx.has_global::<RemoteService>() {
        return;
    }
    let tracked: Vec<(WindowId, AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
        .global::<AppState>()
        .windows
        .iter()
        .map(|w| (w.window_id, w.handle, w.workspace.clone()))
        .collect();

    let shared_profiles = cx
        .try_global::<SharedAgentProfiles>()
        .map(|g| g.config.clone());
    let mut snapshots: BTreeMap<String, WorkspaceSnapshot> = BTreeMap::new();
    for (window_id, handle, weak_ws) in tracked {
        let ws_id = workspace_id_for_window(window_id);
        let profiles_ref = shared_profiles.as_ref();
        let captured = handle
            .update(cx, |_, _, cx| {
                weak_ws
                    .upgrade()
                    .map(|entity| entity.read(cx).snapshot_for_remote(&ws_id, profiles_ref))
            })
            .ok()
            .flatten();
        if let Some(snapshot) = captured {
            snapshots.insert(ws_id, snapshot);
        }
    }

    cx.global::<RemoteService>()
        .bridge
        .sync_workspaces(snapshots);
}

fn dispatch_remote_command(cmd: RemoteCommand, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let target_ws_id = remote_command_workspace_id(&cmd).to_owned();
    let target = cx
        .global::<AppState>()
        .windows
        .iter()
        .find(|w| workspace_id_for_window(w.window_id) == target_ws_id)
        .map(|w| (w.handle, w.workspace.clone()));

    let Some((handle, weak_ws)) = target else {
        warn!(workspace_id = %target_ws_id, "Remote command targeted unknown workspace");
        return;
    };

    let _ = handle.update(cx, |_, window, cx| {
        if let Some(entity) = weak_ws.upgrade() {
            entity.update(cx, |ws, cx| {
                ws.handle_remote_command(cmd, window, cx);
            });
        }
    });
}

fn remote_command_workspace_id(cmd: &RemoteCommand) -> &str {
    match cmd {
        RemoteCommand::SendPrompt { workspace_id, .. }
        | RemoteCommand::SendQueuedPromptNow { workspace_id, .. }
        | RemoteCommand::CancelTurn { workspace_id, .. }
        | RemoteCommand::RespondPermission { workspace_id, .. }
        | RemoteCommand::RespondPlan { workspace_id, .. }
        | RemoteCommand::SetConfigOption { workspace_id, .. }
        | RemoteCommand::CreateChat { workspace_id, .. }
        | RemoteCommand::RestoreArchivedChat { workspace_id, .. }
        | RemoteCommand::ArchiveChat { workspace_id, .. }
        | RemoteCommand::RefreshGit { workspace_id } => workspace_id,
    }
}
