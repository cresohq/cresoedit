//! An open connection to the manager, as a client sees it.

use std::sync::{Arc, mpsc as std_mpsc};

use tokio::sync::mpsc;

use crate::connection::{self, Listener, Stop};
use crate::endpoint::Stream;
use crate::greeting::Greeting;
use crate::inbox::{Inbox, Message};
use crate::outbox::{Outbox, Sender};
use crate::wire::{Bye, Frame, WireError};

/// Events waiting for the program. When it does not fetch them, the connection stops reading,
/// and the manager notices that this client does not keep up.
const MAX_EVENTS: usize = 32;

/// Something that happened on the connection.
#[derive(Debug)]
pub enum ClientEvent {
    /// The manager said something.
    Message(Message),
    /// Everything was sent after [`crate::SendError::Full`].
    Room,
    /// The connection has ended. Nothing follows.
    Closed(Closed),
}

/// Why the connection to the manager ended.
#[derive(Debug)]
pub enum Closed {
    /// This client ended it.
    ByClient,
    /// A newer program took over: connect again.
    HandedOver,
    /// The manager is gone, on purpose or because it crashed: connect again.
    Gone,
    /// A message was not understood, or the connection failed.
    Broken(WireError),
}

/// A connection to the manager. Dropping it ends the connection.
#[derive(Debug)]
pub struct Client {
    sender: Sender,
    events: mpsc::Receiver<ClientEvent>,
    manager: Greeting,
    /// Closed by the thread of the connection when it is done.
    done: std_mpsc::Receiver<()>,
}

/// The part of a [`Client`] that runs on the thread of the connection.
#[derive(Debug)]
pub(crate) struct Line {
    stream: Stream,
    outbox: Arc<Outbox>,
    events: mpsc::Sender<ClientEvent>,
    _done: std_mpsc::Sender<()>,
}

pub(crate) fn open(stream: Stream, manager: Greeting) -> (Client, Line) {
    let outbox = Arc::<Outbox>::default();
    let (events_sender, events) = mpsc::channel(MAX_EVENTS);
    let (done_sender, done) = std_mpsc::channel();
    let client = Client {
        sender: Sender(Arc::clone(&outbox)),
        events,
        manager,
        done,
    };
    let line = Line {
        stream,
        outbox,
        events: events_sender,
        _done: done_sender,
    };
    (client, line)
}

impl Client {
    /// What the manager said about itself.
    #[must_use]
    pub const fn manager(&self) -> &Greeting {
        &self.manager
    }

    /// Sends messages; can be cloned and used on any thread.
    #[must_use]
    pub const fn sender(&self) -> &Sender {
        &self.sender
    }

    /// Waits for the next event, on any executor. `None` after [`ClientEvent::Closed`].
    pub async fn next(&mut self) -> Option<ClientEvent> {
        self.events.recv().await
    }

    /// Blocks until the next event. `None` after [`ClientEvent::Closed`]. Not within an async
    /// runtime.
    pub fn next_blocking(&mut self) -> Option<ClientEvent> {
        self.events.blocking_recv()
    }

    /// Ends the connection and waits, at most about a second, until everything was sent.
    pub fn close(mut self) {
        self.sender.disconnect();
        self.events.close();
        // Nothing is ever sent: the thread closes its end when it is done.
        let _ = self.done.recv();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.sender.disconnect();
    }
}

impl Line {
    /// Runs the connection until it ends.
    pub(crate) async fn run(self) {
        let listener = ClientSide {
            events: self.events,
            inbox: tokio::sync::Mutex::default(),
        };
        let closed = match connection::run(self.stream, &self.outbox, &listener).await {
            Stop::Ended => Closed::ByClient,
            Stop::Bye(Bye::HandedOver) => Closed::HandedOver,
            Stop::Bye(Bye::InvalidMessage) => {
                Closed::Broken(WireError::Unexpected("the manager did not understand"))
            }
            Stop::Closed | Stop::Bye(_) => Closed::Gone,
            Stop::Broken(err) => Closed::Broken(err),
        };
        // Nobody is left to hear it when the client was dropped.
        let _ = listener.events.send(ClientEvent::Closed(closed)).await;
    }
}

struct ClientSide {
    events: mpsc::Sender<ClientEvent>,
    inbox: tokio::sync::Mutex<Inbox>,
}

impl Listener for ClientSide {
    async fn heard(&self, frame: Frame) -> Result<(), WireError> {
        match frame {
            Frame::Message { body, attachments } => {
                let message = self.inbox.lock().await.message(body, attachments)?;
                // A dropped client ends the connection by itself.
                let _ = self.events.send(ClientEvent::Message(message)).await;
            }
            Frame::Piece {
                message,
                attachment,
                data,
            } => self.inbox.lock().await.piece(message, attachment, &data)?,
            Frame::Hello(_) => return Err(WireError::Unexpected("a second greeting")),
            Frame::HandOver
            | Frame::Waiting(_)
            | Frame::TakeOver
            | Frame::StopWork
            | Frame::Bye { .. }
            | Frame::Unknown => {}
        }
        Ok(())
    }

    async fn room(&self) {
        let _ = self.events.send(ClientEvent::Room).await;
    }
}
