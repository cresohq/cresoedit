//! The chat manager: a program without a window that runs the chats of one user for every editor.
//!
//! The connections are looked after by `creso-manager` on this thread; the chat logic has a
//! thread of its own (`Logic`) and hears about them through a channel.

mod freed;
mod thread;

use std::collections::HashMap;
use std::io;
use std::process::Child;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use creso_agents::kept::{self, Keeper, Tie};
use creso_chats_client::line::Incoming;
use creso_manager::{
    Children, Ended, Greeting, Left, Manager, Message, Options, Peer, Place, ServeError, Service,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tracing::{debug, info, warn};

use self::thread::{Event, Logic};

/// How long saving and ending the agents may take before the manager ends anyway.
const END_LIMIT: Duration = Duration::from_secs(20);

/// Runs the manager of this user on this thread until no editor is left. `release` gives freed
/// memory back to the system; it is called on a background thread after big work.
///
/// Call it only after [`creso_manager::manager_requested`], and end the process then.
///
/// # Errors
/// When this user already has one, or its folder or socket cannot be used.
pub fn run(release: fn()) -> Result<Ended, ServeError> {
    run_as(Place::of_user(), Greeting::own(&[]), release)
}

/// Like [`run`], found in `place` and with what it says about itself.
///
/// # Errors
/// As [`run`].
pub fn run_as(place: Place, greeting: Greeting, release: fn()) -> Result<Ended, ServeError> {
    let options = Options {
        // Agents end with the last editor.
        goes_on_alone: false,
        ..Options::new(place, greeting)
    };
    info!("The chat manager starts");
    let ended = creso_manager::serve(options, |manager| Chats::start(manager, release))?;
    info!(?ended, "The chat manager ends");
    Ok(ended)
}

/// Passes on what happens on the connections.
struct Chats {
    events: UnboundedSender<Event>,
    incoming: Mutex<HashMap<u64, Incoming>>,
    /// Closed when the chat logic is done.
    done: Mutex<mpsc::Receiver<()>>,
}

impl Chats {
    fn start(manager: &Manager, release: fn()) -> io::Result<Self> {
        kept::end_programs_with(EndsWithManager(manager.children().clone()));
        let (events, heard) = unbounded_channel();
        let (finished, done) = mpsc::channel();
        Logic::start(manager.clone(), release, heard, finished)?;
        Ok(Self {
            events,
            incoming: Mutex::default(),
            done: Mutex::new(done),
        })
    }

    fn incoming(&self) -> MutexGuard<'_, HashMap<u64, Incoming>> {
        self.incoming.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pass_on(&self, event: Event) {
        if self.events.send(event).is_err() {
            warn!("The chat logic does not run any more");
        }
    }
}

impl Service for Chats {
    fn joined(&self, client: &Arc<Peer>) {
        debug!(id = client.id(), release = %client.greeting().release, "An editor connected");
        self.incoming().insert(client.id(), Incoming::default());
        self.pass_on(Event::Joined(Arc::clone(client)));
    }

    fn message(&self, client: &Arc<Peer>, message: Message) {
        let taken = match self.incoming().get_mut(&client.id()) {
            Some(incoming) => incoming.take(message),
            None => return,
        };
        match taken {
            Ok(messages) => {
                for message in messages {
                    self.pass_on(Event::Said(client.id(), Box::new(message)));
                }
            }
            Err(error) => {
                warn!(%error, "An editor says something unknown: ending its connection");
                client.sender().disconnect();
            }
        }
    }

    fn room(&self, client: &Arc<Peer>) {
        self.pass_on(Event::Room(client.id()));
    }

    fn left(&self, client: &Arc<Peer>, why: &Left) {
        debug!(id = client.id(), ?why, "An editor is gone");
        self.incoming().remove(&client.id());
        self.pass_on(Event::Left(client.id()));
    }

    fn ending(&self) {
        self.pass_on(Event::End);
        let done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        // Closed once everything is saved.
        if done.recv_timeout(END_LIMIT) == Err(mpsc::RecvTimeoutError::Timeout) {
            warn!("Saving the chats takes too long");
        }
    }
}

/// Agents and CLIs end with the manager, even when it crashes.
struct EndsWithManager(Children);

impl Keeper for EndsWithManager {
    fn keep(&self, child: &mut Child) -> io::Result<Tie> {
        Ok(Box::new(self.0.tie(child)?))
    }
}
