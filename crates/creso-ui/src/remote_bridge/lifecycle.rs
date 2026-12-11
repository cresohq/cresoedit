//! Serialized background lifecycle worker for starting and stopping [`RemoteServerHandle`]
//! instances off the GPUI UI thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use creso_remote::{RemoteBridge, RemoteServerConfig, RemoteServerHandle, RemoteServerStatus};
use gpui_kit::App;
use tracing::warn;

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
    /// Starting the server for `generation` failed.
    Failed {
        generation: u64,
        config: RemoteServerConfig,
        attempt: usize,
        addr_in_use: bool,
    },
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
            let mut current: Option<RemoteServerHandle> = None;

            while let Ok(first) = cmd_rx.recv().await {
                let mut batch = LifecycleBatch::default();
                batch.ingest(first);
                while let Ok(next) = cmd_rx.try_recv() {
                    batch.ingest(next);
                }

                if let Some(handle) = current.take() {
                    handle.stop();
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

                match RemoteServerHandle::start(&config, bridge.clone()) {
                    Ok(handle) => {
                        if latest_generation.load(Ordering::Acquire) != generation {
                            handle.stop();
                            continue;
                        }
                        current = Some(handle);
                        let _ = event_tx.try_send(ServerLifecycleEvent::Started { generation });
                    }
                    Err(err) => {
                        if latest_generation.load(Ordering::Acquire) != generation {
                            continue;
                        }
                        warn!(?err, "Could not start remote companion server");
                        bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
                        let _ = event_tx.try_send(ServerLifecycleEvent::Failed {
                            generation,
                            config,
                            attempt,
                            addr_in_use: is_addr_in_use(&err),
                        });
                    }
                }
            }

            if let Some(handle) = current.take() {
                handle.stop();
            }
        })
        .detach();

    (cmd_tx, event_rx)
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
