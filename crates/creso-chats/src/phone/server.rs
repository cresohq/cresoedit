//! Starting and stopping the server for the phones, off the thread of the logic.

use creso_chats_client::computers::ComputerStore;
use creso_core::RemoteAccessConfig;
use creso_remote::{
    Claim, HandoverPaths, RemoteBridge, RemoteError, RemoteServerConfig, RemoteServerHandle,
    RemoteServerStatus, ServerLease, Standby, Waiter, bind_retry_delay, standby_retry_delay,
};
use tracing::{info, warn};

use super::{Phone, connect};
use crate::context::AsyncCx;

/// What decides about the server: with another one it starts again.
pub(super) fn server_config(remote: &RemoteAccessConfig) -> Option<RemoteServerConfig> {
    remote.enabled.then(|| RemoteServerConfig {
        bind_addr: remote.bind_mode.bind_addr().to_owned(),
        port: remote.port,
        public_url: remote.normalized_public_url(),
        smart_relay: remote.smart_relay().map(str::to_owned),
    })
}

/// The running server, with the lease that tells other programs the port is taken. Dropping it
/// waits until its connections are closed.
#[derive(Debug)]
pub(super) struct Serving {
    /// First, so that whoever waits for the lease finds the port free.
    _server: RemoteServerHandle,
    /// `None` when the files for it could not be used; the server then runs without it.
    _lease: Option<ServerLease>,
}

enum Start {
    Serving(Serving),
    /// Another CresoEdit serves the port: an older version, or a debug build.
    Taken(Option<Waiter>),
    Failed(RemoteError),
}

/// Blocks.
fn start(config: &RemoteServerConfig, bridge: &RemoteBridge) -> Start {
    let lease = match creso_remote::claim(&HandoverPaths::for_port(config.port)) {
        Ok(Claim::Acquired(lease)) => Some(lease),
        Ok(Claim::HeldByOther(waiter)) => return Start::Taken(waiter),
        Err(err) => {
            warn!(%err, "Serving the phones without telling other programs");
            None
        }
    };
    // Another program may have paired or removed devices while it served the port.
    bridge.reload_devices();
    match RemoteServerHandle::start(config, bridge.clone()) {
        Ok(server) => Start::Serving(Serving {
            _server: server,
            _lease: lease,
        }),
        Err(err) => Start::Failed(err),
    }
}

/// Starts the server once `before` is closed, and tries again as long as another program has the
/// port.
#[expect(clippy::future_not_send, reason = "runs on the thread of the logic")]
pub(super) async fn serve(
    config: RemoteServerConfig,
    allow_approvals: bool,
    before: Option<Serving>,
    cx: &AsyncCx,
) {
    let background = cx.background_executor().clone();
    let prepare = background.spawn(async move {
        drop(before);
        RemoteBridge::with_default_store(allow_approvals)
    });
    let bridge = prepare.await;
    let store = ComputerStore::of_user()
        .inspect_err(|error| warn!(%error, "Computers are not connected by themselves"));
    cx.update(|cx| {
        if let Ok(store) = store {
            connect::use_store(store, cx);
        }
        Phone::use_bridge(&bridge, cx);
    });
    let mut attempt = 0;
    loop {
        let (server, with) = (config.clone(), bridge.clone());
        let started = background.spawn(async move { start(&server, &with) }).await;
        let retry = match started {
            Start::Serving(serving) => {
                cx.update(|cx| Phone::started(serving, &bridge, cx));
                return;
            }
            Start::Taken(waiter) => {
                info!(port = config.port, "Another CresoEdit serves the phones");
                bridge.set_server_status(RemoteServerStatus::Standby);
                cx.update(Phone::refresh_status);
                if let Some(waiter) = waiter {
                    let (free, freed) = async_channel::bounded::<()>(1);
                    let waiting = Standby::spawn(waiter, move || drop(free));
                    match waiting {
                        Ok(waiting) => {
                            // It closes when the other program ends.
                            let _ = freed.recv().await;
                            drop(waiting);
                            attempt += 1;
                            continue;
                        }
                        Err(err) => warn!(%err, "Cannot wait for the program that has the port"),
                    }
                }
                Some(standby_retry_delay(attempt))
            }
            Start::Failed(err) => {
                warn!(%err, "Could not start serving the phones");
                bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
                cx.update(Phone::refresh_status);
                bind_retry_delay(attempt, is_port_in_use(&err))
            }
        };
        let Some(delay) = retry else {
            return;
        };
        attempt += 1;
        background.timer(delay).await;
    }
}

fn is_port_in_use(err: &RemoteError) -> bool {
    matches!(err, RemoteError::Bind { source, .. }
        if source.kind() == std::io::ErrorKind::AddrInUse)
}
