//! A newer client takes over from an older manager.
//!
//! The client holds the lock for starting a manager while the old one ends. Without it, an older
//! client that lost its connection could start an old manager again in between.

use std::fs::File;
use std::io;
use std::pin::pin;
use std::sync::Arc;

use tokio::sync::{Notify, mpsc};
use tracing::debug;

use crate::client::{self, Client, Line};
use crate::connect::{ConnectError, Connector, on_own_thread};
use crate::connection::write;
use crate::jobs::WorkReport;
use crate::wire::{self, Bye, Frame, WireError};

const MAX_EVENTS: usize = 4;

/// How far a handover is.
#[derive(Debug)]
pub enum HandoverEvent {
    /// The old manager goes on until this is done.
    Waiting(WorkReport),
    /// The handover is over: the connection to the new manager, or why there is none.
    Done(Result<Client, ConnectError>),
}

/// A handover that is going on. Dropping it before the end leaves the old manager in place.
#[derive(Debug)]
pub struct Handover {
    events: mpsc::Receiver<HandoverEvent>,
    now: Arc<Notify>,
}

impl Handover {
    pub(crate) fn start(connector: Connector) -> io::Result<Self> {
        let (sender, events) = mpsc::channel(MAX_EVENTS);
        let now = Arc::<Notify>::default();
        let stop = Arc::clone(&now);
        on_own_thread(async move {
            let line = match take_over(&connector, &sender, &stop).await {
                Ok(Some((client, line))) => (Ok(client), Some(line)),
                Ok(None) => return,
                Err(err) => (Err(err), None),
            };
            let (result, line) = line;
            // Nobody waits anymore: the dropped client ends the connection.
            let _ = sender.send(HandoverEvent::Done(result)).await;
            drop(sender);
            if let Some(line) = line {
                line.run().await;
            }
        })?;
        Ok(Self { events, now })
    }

    /// Does not wait any longer: the old manager stops what works.
    pub fn now(&self) {
        self.now.notify_one();
    }

    /// Waits for the next event, on any executor. `None` after [`HandoverEvent::Done`].
    pub async fn next(&mut self) -> Option<HandoverEvent> {
        self.events.recv().await
    }

    /// Blocks until the next event. `None` after [`HandoverEvent::Done`]. Not within an async
    /// runtime.
    pub fn next_blocking(&mut self) -> Option<HandoverEvent> {
        self.events.blocking_recv()
    }
}

/// Returns `None` when nobody waits for the handover anymore.
async fn take_over(
    connector: &Connector,
    events: &mpsc::Sender<HandoverEvent>,
    now: &Notify,
) -> Result<Option<(Client, Line)>, ConnectError> {
    loop {
        let Some(starting) = end_older(connector, events, now).await? else {
            return Ok(None);
        };
        // If the old one crashed, an old client may have started another old one meanwhile.
        match connector.establish(starting).await {
            Ok((stream, manager)) if !connector.greeting.is_newer_than(&manager) => {
                return Ok(Some(client::open(stream, manager)));
            }
            Ok(_) | Err(ConnectError::ManagerOutdated(_)) => {}
            Err(err) => return Err(err),
        }
    }
}

/// Waits until the older manager, if there is one, has nothing to do and ends it. Returns the
/// lock for starting the next one, if this client got it, and `None` in place of everything when
/// nobody waits for the handover anymore.
async fn end_older(
    connector: &Connector,
    events: &mpsc::Sender<HandoverEvent>,
    now: &Notify,
) -> Result<Option<Option<File>>, ConnectError> {
    let Some((stream, manager)) = connector.manager().await? else {
        return Ok(Some(None));
    };
    if !connector.greeting.is_newer_than(&manager) {
        return Err(ConnectError::NotNewer(manager));
    }
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut starting = None;
    let mut asked = write(&mut writer, &Frame::HandOver).await;
    while asked.is_ok() {
        // A frame that arrived in part must not be lost.
        let mut heard = pin!(wire::read(&mut reader));
        let heard = loop {
            tokio::select! {
                // First: whoever dropped the handover must not get one anymore.
                biased;
                () = events.closed() => return Ok(None),
                () = now.notified() => {
                    if let Err(err) = write(&mut writer, &Frame::StopWork).await {
                        // Reading tells that it is gone.
                        debug!(%err, "Could not ask the chat manager to stop its work");
                    }
                }
                heard = &mut heard => break heard,
            }
        };
        match heard {
            Ok(Some(Frame::Waiting(report))) if report.total > 0 => {
                starting = None;
                if events.send(HandoverEvent::Waiting(report)).await.is_err() {
                    return Ok(None);
                }
            }
            Ok(Some(Frame::Waiting(_))) => {
                if starting.is_none() {
                    starting = Some(connector.lock_start().await?);
                }
                if events.is_closed() {
                    return Ok(None);
                }
                // Refused if something works again: the next report says so.
                asked = write(&mut writer, &Frame::TakeOver).await;
            }
            Ok(Some(Frame::Bye {
                reason: Bye::NotNewer,
            })) => return Err(ConnectError::NotNewer(manager)),
            // It ended, for this client or for another reason.
            Ok(Some(Frame::Bye { .. }) | None) | Err(WireError::Io(_) | WireError::CutOff) => break,
            Ok(Some(_)) => {}
            Err(err) => return Err(ConnectError::Broken(err)),
        }
    }
    Ok(Some(starting))
}
