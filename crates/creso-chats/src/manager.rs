//! The chat manager: a program without a window that runs the chats of one user for every editor.
//!
//! The connections are looked after by `creso-manager` on this thread; the chat logic has a
//! thread of its own (`Logic`) and hears about them through a channel.

mod asks;
mod awake;
mod freed;
mod reasons;
mod thread;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError, mpsc};
use std::time::Duration;

use creso_agents::kept::{self, Keeper, Tie};
use creso_chats_client::asks::TellAsks;
use creso_chats_client::line::Incoming;
use creso_manager::{
    Children, Ended, Greeting, Left, Manager, MayEnd, Message, Options, Peer, Place, ServeError,
    Service,
};
use creso_remote::IconLoader;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tracing::{debug, info, warn};

use self::thread::{Event, Logic};

/// How long saving and ending the agents may take before the manager ends anyway.
const END_LIMIT: Duration = Duration::from_secs(20);

/// What the program around the manager provides.
#[derive(Debug, Clone, Copy)]
pub struct Parts {
    /// Gives freed memory back to the system. It is called on a background thread after big work.
    pub release: fn(),
    /// Finds the picture of an app icon by its path, for the phones.
    pub icons: IconLoader,
    /// Tells the user that an agent waits for an answer while no program is open.
    pub asks: TellAsks,
}

/// Runs the manager of this user on this thread until no editor is left and nothing works or
/// waits.
///
/// Call it only after [`creso_manager::manager_requested`], and end the process then.
///
/// # Errors
/// When this user already has one, or its folder or socket cannot be used.
pub fn run(parts: Parts) -> Result<Ended, ServeError> {
    run_as(Place::of_user(), Greeting::own(&[]), parts)
}

/// Like [`run`], found in `place` and with what it says about itself.
///
/// # Errors
/// As [`run`].
pub fn run_as(place: Place, greeting: Greeting, parts: Parts) -> Result<Ended, ServeError> {
    let folder = place.folder().to_owned();
    let options = Options::new(place, greeting);
    info!("The chat manager starts");
    let ended = creso_manager::serve(&options, |manager, before| {
        Chats::start(manager, folder.clone(), before.to_vec(), parts)
    })?;
    info!(?ended, "The chat manager ends");
    Ok(ended)
}

/// Passes on what happens on the connections.
struct Chats {
    manager: Manager,
    events: UnboundedSender<Event>,
    incoming: Mutex<HashMap<u64, Incoming>>,
    /// Closed when the chat logic is done.
    done: Mutex<mpsc::Receiver<()>>,
}

/// Starts the programs of the manager that runs in this process.
static CHILDREN: Mutex<Option<Children>> = Mutex::new(None);
static KEEPS: Once = Once::new();

impl Chats {
    fn start(
        manager: &Manager,
        folder: PathBuf,
        before: Vec<u8>,
        parts: Parts,
    ) -> io::Result<Self> {
        *CHILDREN.lock().unwrap_or_else(PoisonError::into_inner) = Some(manager.children().clone());
        // Again only when a new version did not start and this one goes on.
        KEEPS.call_once(|| kept::end_programs_with(EndsWithManager));
        let (events, heard) = unbounded_channel();
        let (finished, done) = mpsc::channel();
        Logic::start(manager.clone(), (folder, before), parts, heard, finished)?;
        Ok(Self {
            manager: manager.clone(),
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
        // Without one the manager is just ending.
        let stay = self.manager.stay().ok();
        self.pass_on(Event::Joined(Arc::clone(client), stay));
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

    fn change_waits(&self, waits: bool) {
        self.pass_on(Event::ChangeWaits(waits));
    }

    fn stop_work(&self) {
        self.pass_on(Event::StopWork);
    }

    fn may_end(&self, ask: MayEnd) {
        // Only its thread knows whether an agent has just begun.
        self.pass_on(Event::MayEnd(ask));
    }

    fn ending(&self, follows: bool) -> Vec<u8> {
        let (next, state) = mpsc::channel();
        self.pass_on(Event::End { follows, next });
        let done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        // Closed once everything is saved.
        if done.recv_timeout(END_LIMIT) == Err(mpsc::RecvTimeoutError::Timeout) {
            warn!("Saving the chats takes too long");
        }
        state.try_recv().unwrap_or_default()
    }
}

/// Agents and CLIs end with the manager, even when it crashes.
struct EndsWithManager;

impl Keeper for EndsWithManager {
    fn keep(&self, child: &mut Child) -> io::Result<Tie> {
        let children = CHILDREN.lock().unwrap_or_else(PoisonError::into_inner);
        let children = children.clone();
        let children = children.ok_or_else(|| io::Error::other("no chat manager runs"))?;
        Ok(Box::new(children.tie(child)?))
    }
}
