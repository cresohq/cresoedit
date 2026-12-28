//! Serialized background lifecycle worker for starting and stopping [`RemoteServerHandle`]
//! instances off the GPUI UI thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use creso_kit::App;
use creso_remote::{
    Claim, HandoverPaths, RemoteBridge, RemoteServerConfig, RemoteServerHandle, RemoteServerStatus,
    ServerLease, Standby, Waiter, bind_retry_delay, standby_retry_delay,
};
use tracing::{info, warn};

/// Commands sent from the UI thread to the background remote-server lifecycle worker.
pub(super) enum ServerLifecycleCmd {
    /// Stops any running server; `done_tx` is dropped once the server thread has exited.
    Stop {
        done_tx: Option<async_channel::Sender<()>>,
    },
    /// Stops any running server, then starts one with `config` if `generation` is still current.
    Start {
        generation: u64,
        config: RemoteServerConfig,
        attempt: usize,
    },
}

/// Notifications posted back to the UI thread after a background server transition completes.
pub(super) enum ServerLifecycleEvent {
    /// A server for `generation` bound its socket and is ready for workspace sync and commands.
    Started { generation: u64 },
    /// Another CresoEdit process serves the port; this one stands by for `generation`.
    ///
    /// `retry_after` is set when the serving process cannot be waited on, so the start is
    /// retried on a timer instead.
    Standby {
        generation: u64,
        config: RemoteServerConfig,
        attempt: usize,
        retry_after: Option<Duration>,
    },
    /// The process that served the port released it; start again to try to take it over.
    /// Keeps `attempt`, so processes that hand a port in use around keep backing off.
    Released {
        generation: u64,
        config: RemoteServerConfig,
        attempt: usize,
    },
    /// Starting the server for `generation` failed; retry after `retry_after` if set.
    Failed {
        generation: u64,
        config: RemoteServerConfig,
        attempt: usize,
        retry_after: Option<Duration>,
    },
}

/// The server this process runs, with the lease that tells other processes the port is taken.
struct Serving {
    handle: RemoteServerHandle,
    /// `None` when the hand-over files could not be used; the server then runs without them.
    lease: Option<ServerLease>,
}

impl Serving {
    /// Stops the server before releasing the lease, so a standby process finds the port free.
    fn stop(self) {
        self.handle.stop();
        drop(self.lease);
    }
}

/// Coalesced batch of queued [`ServerLifecycleCmd`]s waiting to execute after the current server
/// stops.
#[derive(Default)]
struct LifecycleBatch {
    pending_start: Option<(u64, RemoteServerConfig, usize)>,
    done_waiters: Vec<async_channel::Sender<()>>,
}

impl LifecycleBatch {
    fn ingest(&mut self, cmd: ServerLifecycleCmd) {
        match cmd {
            ServerLifecycleCmd::Stop { done_tx } => {
                self.pending_start = None;
                if let Some(tx) = done_tx {
                    self.done_waiters.push(tx);
                }
            }
            ServerLifecycleCmd::Start {
                generation,
                config,
                attempt,
            } => {
                self.pending_start = Some((generation, config, attempt));
            }
        }
    }
}

/// Runs all [`RemoteServerHandle`] stop and start calls sequentially on the background executor
/// so stopping an old server never blocks the UI thread and a restart waits for the old socket
/// to close before rebinding.
pub(super) fn spawn_lifecycle_worker(
    bridge: RemoteBridge,
    latest_generation: Arc<AtomicU64>,
    cx: &App,
) -> (
    async_channel::Sender<ServerLifecycleCmd>,
    async_channel::Receiver<ServerLifecycleEvent>,
) {
    let (cmd_tx, cmd_rx) = async_channel::unbounded::<ServerLifecycleCmd>();
    let (event_tx, event_rx) = async_channel::unbounded::<ServerLifecycleEvent>();

    cx.background_executor()
        .spawn(async move {
            let mut current: Option<Serving> = None;
            let mut standby: Option<Standby> = None;

            while let Ok(first) = cmd_rx.recv().await {
                let mut batch = LifecycleBatch::default();
                batch.ingest(first);
                while let Ok(next) = cmd_rx.try_recv() {
                    batch.ingest(next);
                }

                drop(standby.take());
                if let Some(serving) = current.take() {
                    serving.stop();
                    let stale_cmds = bridge.command_receiver();
                    while stale_cmds.try_recv().is_ok() {}
                }
                if batch.pending_start.is_none() {
                    bridge.set_server_status(RemoteServerStatus::Stopped);
                }
                drop(batch.done_waiters);

                let Some((generation, config, attempt)) = batch.pending_start else {
                    continue;
                };
                if latest_generation.load(Ordering::Acquire) != generation {
                    continue;
                }

                let start = StartRequest {
                    generation,
                    config,
                    attempt,
                };
                match start_or_stand_by(start, &bridge, &latest_generation, &event_tx) {
                    StartOutcome::Serving(serving) => current = Some(serving),
                    StartOutcome::Standby(waiting) => standby = waiting,
                    StartOutcome::Nothing => {}
                }
            }

            drop(standby.take());
            if let Some(serving) = current.take() {
                serving.stop();
            }
        })
        .detach();

    (cmd_tx, event_rx)
}

/// One start request taken from a [`LifecycleBatch`].
struct StartRequest {
    generation: u64,
    config: RemoteServerConfig,
    attempt: usize,
}

/// What [`start_or_stand_by`] left running.
enum StartOutcome {
    Serving(Serving),
    /// Standing by; `None` when the serving process cannot be waited on.
    Standby(Option<Standby>),
    Nothing,
}

/// Claims the port and starts the server, or stands by while another CresoEdit process serves
/// it. Reports the result to the UI through `event_tx`.
fn start_or_stand_by(
    start: StartRequest,
    bridge: &RemoteBridge,
    latest_generation: &AtomicU64,
    event_tx: &async_channel::Sender<ServerLifecycleEvent>,
) -> StartOutcome {
    let StartRequest {
        generation,
        config,
        attempt,
    } = start;
    let lease = match creso_remote::claim(&HandoverPaths::for_port(config.port)) {
        Ok(Claim::Acquired(lease)) => Some(lease),
        Ok(Claim::HeldByOther(waiter)) => {
            let request = StartRequest {
                generation,
                config,
                attempt,
            };
            return stand_by(request, waiter, bridge, event_tx);
        }
        Err(err) => {
            warn!(
                ?err,
                "Remote Companion hand-over unavailable; starting without it"
            );
            None
        }
    };

    // Another process may have paired or revoked devices while it served the port.
    bridge.reload_devices();
    match RemoteServerHandle::start(&config, bridge.clone()) {
        Ok(handle) => {
            let serving = Serving { handle, lease };
            if latest_generation.load(Ordering::Acquire) != generation {
                serving.stop();
                return StartOutcome::Nothing;
            }
            let _ = event_tx.try_send(ServerLifecycleEvent::Started { generation });
            StartOutcome::Serving(serving)
        }
        Err(err) => {
            drop(lease);
            if latest_generation.load(Ordering::Acquire) != generation {
                return StartOutcome::Nothing;
            }
            warn!(?err, "Could not start remote companion server");
            bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
            let _ = event_tx.try_send(ServerLifecycleEvent::Failed {
                generation,
                config,
                attempt,
                retry_after: bind_retry_delay(attempt, is_addr_in_use(&err)),
            });
            StartOutcome::Nothing
        }
    }
}

fn stand_by(
    request: StartRequest,
    waiter: Option<Waiter>,
    bridge: &RemoteBridge,
    event_tx: &async_channel::Sender<ServerLifecycleEvent>,
) -> StartOutcome {
    let StartRequest {
        generation,
        config,
        attempt,
    } = request;
    bridge.reload_devices();
    bridge.set_server_status(RemoteServerStatus::Standby);
    let released_tx = event_tx.clone();
    let released_config = config.clone();
    let waiting = waiter.and_then(|waiter| {
        Standby::spawn(waiter, move || {
            let _ = released_tx.try_send(ServerLifecycleEvent::Released {
                generation,
                config: released_config,
                attempt,
            });
        })
        .inspect_err(|err| warn!(?err, "Could not wait for the Remote Companion hand-over"))
        .ok()
    });
    info!(
        port = config.port,
        waiting = waiting.is_some(),
        "Remote Companion served by another CresoEdit process; standing by"
    );
    let retry_after = waiting.is_none().then(|| standby_retry_delay(attempt));
    let _ = event_tx.try_send(ServerLifecycleEvent::Standby {
        generation,
        config,
        attempt,
        retry_after,
    });
    StartOutcome::Standby(waiting)
}

fn is_addr_in_use(err: &creso_remote::RemoteError) -> bool {
    matches!(
        err,
        creso_remote::RemoteError::Bind { source, .. }
            if source.kind() == std::io::ErrorKind::AddrInUse
    )
}

#[cfg(test)]
mod tests {
    use creso_remote::RemoteServerConfig;

    use super::{LifecycleBatch, ServerLifecycleCmd};

    fn cfg(port: u16) -> RemoteServerConfig {
        RemoteServerConfig {
            bind_addr: String::from("127.0.0.1"),
            port,
            public_url: None,
        }
    }

    #[test]
    fn coalesces_queued_lifecycle_commands_to_latest_intent() {
        let mut batch = LifecycleBatch::default();
        let (done_tx, done_rx) = async_channel::bounded::<()>(1);

        batch.ingest(ServerLifecycleCmd::Start {
            generation: 1,
            config: cfg(8080),
            attempt: 0,
        });
        batch.ingest(ServerLifecycleCmd::Stop {
            done_tx: Some(done_tx),
        });
        assert!(batch.pending_start.is_none());
        assert_eq!(batch.done_waiters.len(), 1);
        assert!(!done_rx.is_closed());

        batch.ingest(ServerLifecycleCmd::Start {
            generation: 2,
            config: cfg(9090),
            attempt: 0,
        });
        assert_eq!(batch.pending_start, Some((2, cfg(9090), 0)));
        assert_eq!(batch.done_waiters.len(), 1);

        batch.ingest(ServerLifecycleCmd::Stop { done_tx: None });
        assert!(batch.pending_start.is_none());
        drop(batch.done_waiters);
        assert!(done_rx.is_closed());
    }
}
