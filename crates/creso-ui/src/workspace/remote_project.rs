//! Remote (SSH) projects in the workspace: the connect dialog, the connection state shown in
//! the status bar, and a monitor that notices a dropped connection.
//!
//! Local projects only pay for a path prefix check: no timer, no `ssh` process.

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_kit::{
    AppContext as _, Context, Div, Entity, Focusable as _, InteractiveElement as _, Task, Window,
};
use creso_ssh::registry;

use super::CresoWorkspace;
use super::session::RestoredTabs;
use crate::modals::ActiveModal;
use crate::ssh_remote::{SshConnectDialog, SshConnectEvent, fields_for_root};

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// How often the connection of the active remote project is checked.
const MONITOR_INTERVAL: Duration = Duration::from_secs(3);

/// The SSH connection of the active project, as the status bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RemoteStatus {
    /// SSH destination (config alias or `user@host`).
    pub(crate) host: String,
    /// Who is logged in where: `user@hostname[:port]`.
    pub(crate) identity: String,
    pub(crate) connected: bool,
}

/// Remote state of the active project; empty for local projects.
#[derive(Default)]
pub(crate) struct RemoteProjectState {
    pub(crate) status: Option<RemoteStatus>,
    /// Shown once the project opened (it would be replaced by "Opened …" otherwise).
    pending_notice: Option<String>,
    /// Set by Remote: Disconnect, so the drop it causes is not reported as a failure.
    user_disconnected: bool,
    monitor: Option<Task<()>>,
}

/// Registers File → Connect to SSH Host… on the workspace root.
pub(super) fn with_remote_actions(root: Div, cx: &WorkspaceCx<'_>) -> Div {
    root.on_action(
        cx.listener(|ws, _: &crate::actions::ConnectSshHost, window, cx| {
            open_ssh_connect(ws, window, cx);
        }),
    )
}

/// File → Connect to SSH Host…: the empty connect dialog.
pub(crate) fn open_ssh_connect(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    present_ssh_connect(ws, None, None, window, cx);
}

/// Reconnects the active remote project (status bar badge, Remote: Reconnect).
pub(crate) fn reconnect_remote_project(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let root = active_remote_root(ws);
    if root.is_none() {
        ws.set_info(tr!("remote.remote_project.the_open_project_is_not_on"));
        cx.notify();
        return;
    }
    present_ssh_connect(ws, root.as_deref(), None, window, cx);
}

/// Remote: Disconnect. Open tabs keep their contents; saving fails until reconnected.
pub(crate) fn disconnect_remote_project(
    ws: &mut CresoWorkspace,
    _window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(connection) = active_remote_connection(ws) else {
        ws.set_info(tr!("remote.remote_project.no_ssh_host_is_connected_for"));
        cx.notify();
        return;
    };
    ws.explorer.remote.user_disconnected = true;
    cx.background_executor()
        .spawn(async move { connection.close() })
        .detach();
}

/// Remote: Install Watch Helper: offers the helper again after it was refused.
pub(crate) fn offer_remote_helper(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let (Some(root), Some(connection)) = (active_remote_root(ws), active_remote_connection(ws))
    else {
        ws.set_info(tr!(
            "remote.remote_project.connect_the_projects_ssh_host_first"
        ));
        cx.notify();
        return;
    };
    let host = connection.host_name().to_owned();
    if connection.info().helper_installed {
        ws.set_info(tr!(
            "remote.remote_project.the_watch_helper_is_already_installed",
            host
        ));
        cx.notify();
        return;
    }
    let dialog = cx.new(|cx| SshConnectDialog::offer_helper(connection, root, window, cx));
    present_ssh_dialog(ws, dialog, None, window, cx);
}

/// Opens a remote project only once its host is connected: otherwise shows the connect
/// dialog for it and returns `None`. Local paths and connected hosts get `restore` back.
pub(super) fn connect_before_open(
    ws: &mut CresoWorkspace,
    dir: &Path,
    restore: RestoredTabs,
    window: &Window,
    cx: &mut WorkspaceCx<'_>,
) -> Option<RestoredTabs> {
    let Some(host) = creso_ssh::host_of(dir) else {
        return Some(restore);
    };
    if registry::get(host).is_some() {
        return Some(restore);
    }
    ws.finish_session_restore(window, cx);
    let root = dir.to_path_buf();
    cx.defer_in(window, move |ws, window, cx| {
        present_ssh_connect(ws, Some(&root), Some(restore), window, cx);
    });
    None
}

/// Updates the remote state after the project at `root` opened.
pub(super) fn sync_remote_project(ws: &mut CresoWorkspace, root: &Path, cx: &WorkspaceCx<'_>) {
    let Some(host) = creso_ssh::host_of(root).map(ToOwned::to_owned) else {
        if ws.explorer.remote.status.is_some() || ws.explorer.remote.monitor.is_some() {
            ws.explorer.remote = RemoteProjectState::default();
        }
        return;
    };
    let connection = registry::get(&host);
    ws.explorer.remote.status = Some(RemoteStatus {
        identity: connection
            .as_ref()
            .map_or_else(|| host.clone(), |live| live.info().identity()),
        connected: connection.is_some(),
        host: host.clone(),
    });
    ws.explorer.remote.user_disconnected = false;
    if let Some(notice) = ws.explorer.remote.pending_notice.take() {
        ws.set_info(notice);
    }
    ws.explorer.remote.monitor = Some(cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(MONITOR_INTERVAL).await;
            let probe_host = host.clone();
            let connected =
                cx.background_executor()
                    .spawn(async move {
                        registry::get(&probe_host).is_some_and(|live| live.is_reachable())
                    })
                    .await;
            let watching = this.update(cx, |ws, cx| {
                note_remote_connection(ws, &host, connected, cx)
            });
            if !matches!(watching, Ok(true)) {
                break;
            }
        }
    }));
}

/// Records the latest connection check; `false` once the project is no longer on `host`.
fn note_remote_connection(
    ws: &mut CresoWorkspace,
    host: &str,
    connected: bool,
    cx: &mut WorkspaceCx<'_>,
) -> bool {
    let active = ws.explorer.root_path().and_then(creso_ssh::host_of) == Some(host);
    let Some(status) = ws
        .explorer
        .remote
        .status
        .as_mut()
        .filter(|status| active && status.host == host)
    else {
        ws.explorer.remote.status = None;
        return false;
    };
    if status.connected == connected {
        return true;
    }
    status.connected = connected;
    // The agents use the same connection.
    creso_ui_agents::chats::about_changed(cx);
    let user_disconnected = std::mem::take(&mut ws.explorer.remote.user_disconnected);
    if connected {
        ws.set_info(tr!("remote.remote_project.reconnected_to", host));
    } else if user_disconnected {
        ws.set_info(tr!(
            "remote.remote_project.disconnected_from_open_tabs_keep_their",
            host
        ));
    } else {
        ws.set_error(tr!(
            "remote.remote_project.lost_the_ssh_connection_to_open",
            host
        ));
    }
    cx.notify();
    true
}

fn active_remote_root(ws: &CresoWorkspace) -> Option<PathBuf> {
    ws.explorer
        .root_path()
        .filter(|root| creso_ssh::is_remote(root))
        .map(Path::to_path_buf)
}

fn active_remote_connection(ws: &CresoWorkspace) -> Option<std::sync::Arc<creso_ssh::Connection>> {
    let root = ws.explorer.root_path()?;
    registry::get(creso_ssh::host_of(root)?)
}

fn present_ssh_connect(
    ws: &mut CresoWorkspace,
    root: Option<&Path>,
    restore: Option<RestoredTabs>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let fields = root.and_then(fields_for_root);
    let declined = ws.config.remote_helper_declined.clone();
    let dialog = cx.new(|cx| SshConnectDialog::new(fields, declined, window, cx));
    present_ssh_dialog(ws, dialog, restore, window, cx);
}

fn present_ssh_dialog(
    ws: &mut CresoWorkspace,
    dialog: Entity<SshConnectDialog>,
    restore: Option<RestoredTabs>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let mut restore = restore;
    let subscription = cx.subscribe_in(
        &dialog,
        window,
        move |ws, _, event: &SshConnectEvent, window, cx| match event {
            SshConnectEvent::Cancel => ws.dismiss_modal(window, cx),
            SshConnectEvent::HelperDeclined { host } => {
                if ws.config.decline_remote_helper(host) {
                    ws.persist_config_async(cx);
                }
            }
            SshConnectEvent::HelperInstalled { host } => {
                if ws.config.allow_remote_helper(host) {
                    ws.persist_config_async(cx);
                }
            }
            SshConnectEvent::Opened { root, notice } => {
                ws.dismiss_modal(window, cx);
                ws.explorer.remote.pending_notice.clone_from(notice);
                match restore.take() {
                    Some(tabs) => ws.open_project_with_restore_async(root, tabs, window, cx),
                    None => ws.open_project_async(root, window, cx),
                }
            }
        },
    );
    let focus = dialog.read(cx).focus_handle(cx);
    ws.present_modal(
        ActiveModal::SshConnect {
            dialog,
            _subscription: subscription,
        },
        Some(focus),
        window,
        cx,
    );
}
