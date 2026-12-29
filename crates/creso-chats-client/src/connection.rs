//! The connection of an editor to the chat manager.
//!
//! Everything that takes time runs on a thread of its own: finding or starting the manager,
//! waiting for an older one to finish, and turning messages into text and back.

use std::io;
use std::process::ExitStatus;
use std::sync::Arc;
use std::thread;

use async_channel::Receiver;
use creso_manager::{
    Client, ClientEvent, Closed, ConnectError, Connector, HandoverEvent, WorkReport,
};
use tokio::runtime::Builder;
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{info, warn};

use crate::line::{Incoming, LineError, Outgoing};
use crate::protocol::{FromLogic, ToLogic};

/// The sending half. What is said before there is a manager waits for it. Dropping it ends the
/// connection after everything was sent.
#[derive(Debug)]
pub struct Connection {
    says: UnboundedSender<ToLogic>,
    /// Do not wait for an older manager any longer.
    now: Arc<Notify>,
}

/// What happens on the connection.
#[derive(Debug)]
pub enum LineEvent {
    /// There is a manager, and it understands this program.
    Connected,
    /// The manager is of an older version and ends when this is done.
    Waiting(WorkReport),
    Said(FromLogic),
    /// This request cannot be sent, because it names a path that is no text.
    Refused(u64),
    /// The connection has ended, or there never was one. Nothing follows.
    Ended(LineEnd),
}

/// Why there is no connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineEnd {
    /// The manager is gone, most likely because it crashed.
    Lost,
    /// A newer version took over.
    HandedOver,
    /// This program needs the update to this version.
    UpdateThisProgram(String),
    /// The two do not understand each other although their versions say so.
    NotUnderstood,
    /// The manager ended while it started.
    DidNotStart(ExitStatus),
    /// There is one, but it does not answer.
    NotAnswering,
    /// What the system says.
    Failed(String),
}

impl Connection {
    /// Says something. When the connection has ended, that is reported as an event.
    pub fn say(&self, message: ToLogic) {
        // The event that the connection ended is on its way.
        let _ = self.says.send(message);
    }

    /// Does not wait until the older manager of [`LineEvent::Waiting`] is done: it stops what
    /// works.
    pub fn change_now(&self) {
        self.now.notify_one();
    }
}

/// Connects to the manager, and starts it when there is none. Returns at once.
///
/// The events end with [`LineEvent::Ended`], or without it when the connection was dropped: then
/// everything has been sent.
///
/// # Errors
/// When no thread can be started.
pub fn connect(connector: Connector) -> io::Result<(Connection, Receiver<LineEvent>)> {
    let (says, said) = unbounded_channel();
    // The manager sends only a few batches ahead, so this stays short.
    let (events, hears) = async_channel::unbounded();
    let now = Arc::<Notify>::default();
    let hurry = Arc::clone(&now);
    thread::Builder::new()
        .name(String::from("creso-chats-line"))
        .spawn(move || {
            let end = match find(&connector, &events, &hurry) {
                Ok(Some(client)) => attend(client, said, &events),
                Ok(None) => None,
                Err(end) => Some(end),
            };
            if let Some(end) = end {
                info!(?end, "No connection to the chat manager");
                tell(&events, LineEvent::Ended(end));
            }
        })?;
    Ok((Connection { says, now }, hears))
}

/// Tells the editor something. Returns whether it still listens.
fn tell(events: &async_channel::Sender<LineEvent>, event: LineEvent) -> bool {
    events.try_send(event).is_ok()
}

/// Finds or starts a manager that fits. `None` when nobody waits for it any more.
fn find(
    connector: &Connector,
    events: &async_channel::Sender<LineEvent>,
    now: &Notify,
) -> Result<Option<Client>, LineEnd> {
    let error = match connector.connect() {
        Ok(client) => return Ok(Some(client)),
        Err(ConnectError::ManagerOutdated(manager)) => {
            info!(release = %manager.release, "Waiting for an older chat manager to finish");
            let failed = |err: io::Error| LineEnd::Failed(err.to_string());
            let mut handover = connector.hand_over().map_err(failed)?;
            let runtime = Builder::new_current_thread().build().map_err(failed)?;
            loop {
                let next = runtime.block_on(async {
                    loop {
                        tokio::select! {
                            next = handover.next() => break next,
                            () = now.notified() => handover.now(),
                        }
                    }
                });
                match next {
                    Some(HandoverEvent::Waiting(report)) => {
                        if !tell(events, LineEvent::Waiting(report)) {
                            return Ok(None);
                        }
                    }
                    Some(HandoverEvent::Done(Ok(client))) => return Ok(Some(client)),
                    Some(HandoverEvent::Done(Err(error))) => break error,
                    None => return Err(LineEnd::NotAnswering),
                }
            }
        }
        Err(error) => error,
    };
    warn!(%error, "Could not connect to the chat manager");
    Err(match error {
        ConnectError::NotStarted(status) => LineEnd::DidNotStart(status),
        ConnectError::NotAnswering => LineEnd::NotAnswering,
        ConnectError::UpdateThisProgram(manager) => LineEnd::UpdateThisProgram(manager.release),
        ConnectError::Broken(_) => LineEnd::NotUnderstood,
        // An even older one was started meanwhile, or somebody else took over first.
        ConnectError::ManagerOutdated(_) | ConnectError::NotNewer(_) => LineEnd::Lost,
        ConnectError::Io(_) | ConnectError::OtherUser => LineEnd::Failed(error.to_string()),
    })
}

/// Passes messages both ways until the connection ends. `None` when the editor ended it.
fn attend(
    client: Client,
    said: UnboundedReceiver<ToLogic>,
    events: &async_channel::Sender<LineEvent>,
) -> Option<LineEnd> {
    if !tell(events, LineEvent::Connected) {
        return None;
    }
    let runtime = match Builder::new_current_thread().build() {
        Ok(runtime) => runtime,
        Err(err) => return Some(LineEnd::Failed(err.to_string())),
    };
    runtime.block_on(exchange(client, said, events))
}

async fn exchange(
    mut client: Client,
    mut said: UnboundedReceiver<ToLogic>,
    events: &async_channel::Sender<LineEvent>,
) -> Option<LineEnd> {
    let mut outgoing = Outgoing::new(client.sender().clone());
    let mut incoming = Incoming::default();
    let mut ending = false;
    loop {
        let done = tokio::select! {
            message = said.recv(), if !ending => {
                ending = message.is_none();
                message.map_or(Ok(()), |message| say(&mut outgoing, message, events))
            }
            event = client.next() => match event {
                Some(ClientEvent::Message(message)) => match incoming.take(message) {
                    Ok(messages) => {
                        for message in messages {
                            // Nobody listens any more once the editor ends the connection.
                            let _ = events.try_send(LineEvent::Said(message));
                        }
                        Ok(())
                    }
                    Err(error) => Err(error),
                },
                Some(ClientEvent::Room) => outgoing.flush(),
                Some(ClientEvent::Closed(why)) => return Some(ended(&why)),
                None => return Some(LineEnd::Lost),
            },
        };
        match done {
            Ok(()) if ending && outgoing.is_empty() => {
                client.close();
                return None;
            }
            // Why it closed follows from the client.
            Ok(()) | Err(LineError::Closed) => {}
            Err(error) => {
                warn!(%error, "Ending the connection to the chat manager");
                return Some(match error {
                    LineError::NotUnderstood(_) => LineEnd::NotUnderstood,
                    LineError::Closed | LineError::Stuck | LineError::Unsayable(_) => {
                        LineEnd::NotAnswering
                    }
                });
            }
        }
    }
}

/// Sends `message`, or what can be sent of it.
fn say(
    outgoing: &mut Outgoing,
    message: ToLogic,
    events: &async_channel::Sender<LineEvent>,
) -> Result<(), LineError> {
    let error = match outgoing.send(&message) {
        Err(LineError::Unsayable(error)) => error,
        sent => return sent,
    };
    match message {
        ToLogic::Request { number, .. } => {
            tell(events, LineEvent::Refused(number));
        }
        // The others must not be missing because of one.
        ToLogic::Editor(changes) if changes.len() > 1 => {
            for change in changes {
                say(outgoing, ToLogic::Editor(vec![change]), events)?;
            }
            return Ok(());
        }
        ToLogic::Terminal(changes) if changes.len() > 1 => {
            for change in changes {
                say(outgoing, ToLogic::Terminal(vec![change]), events)?;
            }
            return Ok(());
        }
        ToLogic::Editor(_)
        | ToLogic::Terminal(_)
        | ToLogic::Answer { .. }
        | ToLogic::Phone { .. }
        | ToLogic::Got(_)
        | ToLogic::Again(_) => {}
    }
    warn!(%error, "Did not send something to the chat manager");
    Ok(())
}

fn ended(why: &Closed) -> LineEnd {
    match why {
        Closed::HandedOver => LineEnd::HandedOver,
        Closed::ByClient | Closed::Gone => LineEnd::Lost,
        Closed::Broken(error) => {
            warn!(%error, "The connection to the chat manager broke");
            LineEnd::Lost
        }
    }
}
