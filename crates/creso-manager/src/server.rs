//! The manager's side: listens, looks after every client, and knows when to end.

use std::collections::HashMap;
use std::fs::File;
use std::future::{pending, ready};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use std::{io, mem};

use thiserror::Error;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio::time::{Sleep, sleep, timeout};
use tracing::{debug, warn};

use crate::change::{self, Change, Successor};
use crate::children::Children;
use crate::connect::START_LIMIT;
use crate::connection::{self, FAREWELL_LIMIT, GREETING_LIMIT, Listener, Stop, greet, write};
use crate::endpoint::{self, Endpoint, Stream};
use crate::greeting::{Fit, Greeting};
use crate::inbox::{Inbox, Message};
use crate::jobs::{Ending, Jobs, MayEnd, StayGuard, Work, WorkGuard};
use crate::outbox::{Outbox, Sender};
use crate::place::Place;
use crate::signals::AskedToEnd;
use crate::wire::{Bye, Frame, WireError, encode};

/// Connections at the same time. More wait until one ends.
const MAX_CONNECTIONS: usize = 128;
/// How long the manager before this one may take to end, with saving what it has to. As long as
/// a client waits for the new one.
const LOCK_LIMIT: Duration = START_LIMIT;
const LOCK_PAUSE: Duration = Duration::from_millis(5);
/// How long a new manager waits for its first client.
const FIRST_CLIENT_LIMIT: Duration = Duration::from_secs(10);
/// Pause after a failed accept, such as with too many open files, so that it does not spin.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);
/// Long enough to ask the system once whether somebody is connecting.
const LAST_LOOK: Duration = Duration::from_millis(1);

/// What the manager does for its clients.
///
/// The calls come from the thread that looks after all connections, so they must be quick:
/// longer work belongs on another thread, which answers through [`Peer::sender`].
pub trait Service: Send + Sync + 'static {
    /// A client connected.
    fn joined(&self, _client: &Arc<Peer>) {}
    /// A client said something.
    fn message(&self, client: &Arc<Peer>, message: Message);
    /// Everything was sent to a client after [`crate::SendError::Full`].
    fn room(&self, _client: &Arc<Peer>) {}
    /// A client that had joined is gone.
    fn left(&self, _client: &Arc<Peer>, _why: &Left) {}
    /// Whether a new version waits to take over as soon as nothing works. Called when that changes.
    fn change_waits(&self, _waits: bool) {}
    /// A newer program does not want to wait: stop everything that works.
    fn stop_work(&self) {}
    /// The manager wants to end, or hand over. Call [`MayEnd::decide`] once
    /// [`Manager::begin_work`] was called for everything that works, also on another thread.
    fn may_end(&self, ask: MayEnd) {
        ask.decide();
    }
    /// The manager ends after this. Nobody is connected, and no other manager runs yet. Returns
    /// what the next one should know that is not on the disk. It only gets that when it `follows`
    /// at once.
    fn ending(&self, _follows: bool) -> Vec<u8> {
        Vec::new()
    }
}

/// Why a client is gone.
#[derive(Debug)]
pub enum Left {
    /// It closed the connection.
    ByClient,
    /// The manager ended the connection.
    ByManager,
    /// A message was not understood, the connection failed, or [`Service`] panicked.
    Broken(WireError),
}

/// A client of the manager.
#[derive(Debug)]
pub struct Peer {
    id: u64,
    greeting: Greeting,
    sender: Sender,
}

impl Peer {
    /// Number of the connection. It is never used twice by one manager.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// What the client said about itself.
    #[must_use]
    pub const fn greeting(&self) -> &Greeting {
        &self.greeting
    }

    /// Sends messages to the client; can be cloned and used on any thread.
    #[must_use]
    pub const fn sender(&self) -> &Sender {
        &self.sender
    }
}

/// How the manager runs.
#[derive(Debug, Clone)]
pub struct Options {
    /// Where clients find it.
    pub place: Place,
    /// What it says about itself.
    pub greeting: Greeting,
    /// Whether it finishes its work when nobody is connected anymore. Off on Windows, where the
    /// manager ends with the editor.
    pub goes_on_alone: bool,
}

impl Options {
    /// The manager of this user, with the abilities `can`.
    #[must_use]
    pub const fn new(place: Place, greeting: Greeting) -> Self {
        Self {
            place,
            greeting,
            goes_on_alone: cfg!(unix),
        }
    }
}

/// Why the manager ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Nobody was connected and nothing was left to do.
    NothingToDo,
    /// A newer program took over.
    HandedOver,
    /// The user signed out, or the program was removed.
    NotNeeded,
    /// The system or the user asked the process to end.
    Asked,
}

/// Why the manager did not run.
#[derive(Debug, Error)]
pub enum ServeError {
    /// This user already has one.
    #[error("another chat manager is running")]
    AlreadyRunning,
    /// The folder, the locks, or the socket could not be used.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The running manager, as its service sees it. Clones share it.
#[derive(Debug, Clone)]
pub struct Manager {
    jobs: Jobs,
    children: Children,
}

impl Manager {
    /// Keeps the manager running, and in its place during a handover, until the guard is dropped.
    ///
    /// # Errors
    /// When the manager is about to end.
    pub fn begin_work(&self, work: Work) -> Result<WorkGuard, Ending> {
        self.jobs.begin(work)
    }

    /// Keeps the manager running until the guard is dropped, but another manager may take over.
    ///
    /// # Errors
    /// When the manager is about to end.
    pub fn stay(&self) -> Result<StayGuard, Ending> {
        self.jobs.stay()
    }

    /// Starts programs that end with the manager.
    #[must_use]
    pub const fn children(&self) -> &Children {
        &self.children
    }
}

struct Shared<S> {
    service: S,
    greeting: Greeting,
    jobs: Jobs,
    /// Wakes the manager up when a client is here that can work with it.
    used: Notify,
    /// Wakes the manager up when a client wants to take over.
    take_over: Notify,
    /// The program of a client that is newer.
    newer: Mutex<Option<PathBuf>>,
    /// The connections of all clients; `None` once the manager is ending.
    outboxes: Mutex<Option<HashMap<u64, Arc<Outbox>>>>,
}

impl<S> Shared<S> {
    fn outboxes(&self) -> MutexGuard<'_, Option<HashMap<u64, Arc<Outbox>>>> {
        self.outboxes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn newer(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.newer.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Runs the manager on this thread until it ends.
///
/// The process should then exit successfully, or with an error if this returns one: the client
/// that started it tells the two apart. `start` creates its service once it is certain
/// that no other manager runs; nobody can connect before it returned. It gets what
/// [`Service::ending`] of the manager before this one returned, or nothing. It is called again
/// when a new version of the program did not start and this one goes on.
///
/// # Errors
/// When another manager is running, or the folder or socket cannot be used.
pub fn serve<S: Service>(
    options: &Options,
    mut start: impl FnMut(&Manager, &[u8]) -> io::Result<S>,
) -> Result<Ended, ServeError> {
    let (mut succeeds, mut state) = match change::before(&options.greeting)? {
        Before::Nobody => (false, Vec::new()),
        Before::Ended(state) => (true, state),
        Before::GoesOn => return Ok(Ended::NothingToDo),
    };
    options.place.prepare()?;
    // On Windows nothing takes the place of the manager.
    let mut change = Change::new(options.goes_on_alone);
    let mut starting = None;
    loop {
        let lock = lock(&options.place)?;
        let manager = Manager {
            jobs: Jobs::new(),
            children: Children::new(&options.place),
        };
        let service = start(&manager, &state)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let shared = Arc::new(Shared {
            service,
            greeting: options.greeting.clone(),
            jobs: manager.jobs.clone(),
            used: Notify::new(),
            take_over: Notify::new(),
            newer: Mutex::default(),
            outboxes: Mutex::new(Some(HashMap::new())),
        });
        let ended = runtime.block_on(async {
            let endpoint = Endpoint::open(&options.place)?;
            if mem::take(&mut succeeds) {
                change::listens();
            }
            // Others may start a manager again: they find this one.
            drop(starting.take());
            Ok::<_, io::Error>(attend_all(endpoint, &shared, options, &mut change).await)
        });
        // Windows may still wait for a client to read, which must not keep the manager.
        runtime.shutdown_background();
        manager.jobs.end();
        let follows = matches!(ended, Ok(Finish::Continues(..)));
        state = shared.service.ending(follows);
        manager.children.end_all();
        // Only now may the next manager begin.
        drop(lock);
        let (successor, others_wait) = match ended? {
            Finish::Ended(ended) => return Ok(ended),
            Finish::Continues(successor, others_wait) => (successor, others_wait),
        };
        match successor.take_over(state.clone()) {
            Ok(()) => return Ok(Ended::HandedOver),
            Err(err) => change.failed(&err.to_string()),
        }
        starting = Some(others_wait);
    }
}

/// Waits for the manager before this one, which stops listening shortly before it is done.
fn lock(place: &Place) -> Result<File, ServeError> {
    let deadline = Instant::now() + LOCK_LIMIT;
    loop {
        if let Some(lock) = place.lock_manager()? {
            return Ok(lock);
        }
        if Instant::now() >= deadline {
            return Err(ServeError::AlreadyRunning);
        }
        thread::sleep(LOCK_PAUSE);
    }
}

/// The manager before this one, if this process is to take its place.
#[cfg_attr(windows, expect(dead_code, reason = "nothing takes its place there"))]
pub(crate) enum Before {
    /// This process is not.
    Nobody,
    /// It ended and left this.
    Ended(Vec<u8>),
    /// It goes on after all.
    GoesOn,
}

/// Why the manager stops to look after its clients.
enum Finish {
    Ended(Ended),
    /// This program takes over. Nobody else can start a manager while the file is there.
    Continues(Successor, File),
}

/// Looks after all clients until there is a reason to end.
async fn attend_all<S: Service>(
    endpoint: Endpoint,
    shared: &Arc<Shared<S>>,
    options: &Options,
    change: &mut Change,
) -> Finish {
    let mut connections = JoinSet::new();
    let mut ids = 0..;
    let mut attend = |connections: &mut JoinSet<()>, stream| {
        let id = ids.next().unwrap_or(u64::MAX);
        connections.spawn(attend_one(stream, id, Arc::clone(shared)));
    };
    let mut work = shared.jobs.changes();
    let mut asked = AskedToEnd::new();
    let mut waits = false;
    // Dropped with the first client, so that no timer runs from then on.
    let mut first_client = Some(Box::pin(sleep(FIRST_CLIENT_LIMIT)));
    let finish = loop {
        let newer = shared.newer().take();
        if let Some(newer) = newer {
            change.newer_program(newer);
        }
        let alone = connections.is_empty();
        let waited = mem::replace(&mut waits, change.look(alone));
        if waited != waits {
            shared.service.change_waits(waits);
        }
        if alone && change.is_over() {
            break Finish::Ended(Ended::NotNeeded);
        }
        let done = || !options.goes_on_alone || shared.jobs.is_empty();
        if alone && first_client.is_none() && done() {
            // Somebody may be connecting right now.
            match timeout(LAST_LOOK, endpoint.accept()).await {
                Ok(Ok(stream)) => {
                    attend(&mut connections, stream);
                    continue;
                }
                Ok(Err(err)) => warn!(%err, "Could not accept a client"),
                Err(_) => {}
            }
            match may_end(shared, false, &mut asked).await {
                _ if !options.goes_on_alone => break Finish::Ended(Ended::NothingToDo),
                Some(true) => break Finish::Ended(Ended::NothingToDo),
                Some(false) => {}
                None => break Finish::Ended(Ended::Asked),
            }
        }
        if waits && shared.jobs.nothing_works() && !change.start() {
            continue;
        }
        tokio::select! {
            accepted = endpoint.accept(), if connections.len() < MAX_CONNECTIONS => match accepted {
                Ok(stream) => attend(&mut connections, stream),
                Err(err) => {
                    warn!(%err, "Could not accept a client");
                    sleep(ACCEPT_PAUSE).await;
                }
            },
            Some(left) = connections.join_next(), if !connections.is_empty() => {
                if let Err(err) = left {
                    warn!(%err, "Looking after a client failed");
                }
            }
            () = shared.take_over.notified() => {
                match may_end(shared, true, &mut asked).await {
                    Some(true) => break Finish::Ended(Ended::HandedOver),
                    Some(false) => {}
                    None => break Finish::Ended(Ended::Asked),
                }
            }
            greeting = change.next() => {
                let next = greeting.and_then(|greeting| {
                    let alone = connections.is_empty();
                    change.hand_over(&greeting, &shared.greeting, alone, &options.place)
                });
                if let Some((successor, others_wait)) = next {
                    match may_end(shared, true, &mut asked).await {
                        Some(true) => break Finish::Continues(successor, others_wait),
                        // Something works again: the next program starts after that.
                        Some(false) => {}
                        None => break Finish::Ended(Ended::Asked),
                    }
                }
            }
            () = asked.heard() => break Finish::Ended(Ended::Asked),
            // The sender lives as long as `shared`.
            _ = work.changed() => {}
            () = shared.used.notified() => first_client = None,
            () = elapsed(&mut first_client) => first_client = None,
        }
    };
    endpoint.close();
    let open = shared.outboxes().take();
    for outbox in open.into_iter().flat_map(HashMap::into_values) {
        outbox.end(Some(Bye::HandedOver));
    }
    let farewell = async { while connections.join_next().await.is_some() {} };
    if timeout(FAREWELL_LIMIT * 2, farewell).await.is_err() {
        debug!("Some clients did not notice that the chat manager ended");
    }
    connections.shutdown().await;
    finish
}

/// Whether the service has nothing left to do, or `None` when the process is asked to end. The
/// clients are looked after meanwhile.
async fn may_end<S: Service>(
    shared: &Shared<S>,
    only_work: bool,
    asked: &mut AskedToEnd,
) -> Option<bool> {
    let (ask, decision) = shared.jobs.may_end(only_work);
    shared.service.may_end(ask);
    tokio::select! {
        decision = decision => Some(decision.unwrap_or(false)),
        () = asked.heard() => None,
    }
}

/// Waits for the timer, or forever without one.
async fn elapsed(timer: &mut Option<Pin<Box<Sleep>>>) {
    match timer {
        Some(timer) => timer.await,
        None => pending().await,
    }
}

/// Looks after one client until it is gone.
async fn attend_one<S: Service>(mut stream: Stream, id: u64, shared: Arc<Shared<S>>) {
    match endpoint::same_user(&stream) {
        Ok(true) => {}
        Ok(false) => {
            warn!("Refused a client of another user");
            return;
        }
        Err(err) => {
            debug!(%err, "A client was gone before it was looked at");
            return;
        }
    }
    let greeting = match timeout(GREETING_LIMIT, greet(&mut stream, &shared.greeting)).await {
        Ok(Ok(greeting)) => greeting,
        Ok(Err(err)) => {
            debug!(%err, "A client did not introduce itself");
            if !matches!(err, WireError::Io(_) | WireError::CutOff) {
                say_bye(&mut stream, Bye::InvalidMessage).await;
            }
            return;
        }
        Err(_) => return,
    };
    let fit = shared.greeting.fit(&greeting);
    if fit == Fit::OtherIsOlder {
        say_bye(&mut stream, Bye::UpdateNeeded).await;
        return;
    }
    let outbox = Arc::<Outbox>::default();
    let mut side = ManagerSide {
        shared: &shared,
        is_newer: greeting.is_newer_than(&shared.greeting),
        inbox: Mutex::default(),
        asked: Notify::new(),
        outbox: &outbox,
        // A newer protocol: the only thing it can do is take over.
        member: None,
    };
    let Some(_listed) = Listed::new(&shared, id, Arc::clone(&outbox)) else {
        say_bye(&mut stream, Bye::HandedOver).await;
        return;
    };
    if fit == Fit::Same {
        if let Some(program) = &greeting.program
            && side.is_newer
        {
            *shared.newer() = Some(program.clone());
        }
        shared.used.notify_one();
        let peer = Arc::new(Peer {
            id,
            greeting,
            sender: Sender(Arc::clone(&outbox)),
        });
        side.member = Some(Member::join(&shared.service, peer));
    }
    let stop = tokio::select! {
        stop = connection::run(stream, &outbox, &side) => stop,
        () = side.report_work() => Stop::Ended,
    };
    if let Some(member) = &mut side.member {
        member.why = match stop {
            Stop::Closed | Stop::Bye(_) => Left::ByClient,
            Stop::Ended => Left::ByManager,
            Stop::Broken(err) => Left::Broken(err),
        };
    }
}

async fn say_bye(stream: &mut Stream, reason: Bye) {
    let bye = Frame::Bye { reason };
    // The connection ends either way.
    let _ = timeout(FAREWELL_LIMIT, write(stream, &bye)).await;
}

/// A connection that hears when the manager ends, for as long as this exists.
struct Listed<'a, S>(&'a Shared<S>, u64);

impl<'a, S> Listed<'a, S> {
    /// `None` when the manager is ending.
    fn new(shared: &'a Shared<S>, id: u64, outbox: Arc<Outbox>) -> Option<Self> {
        shared.outboxes().as_mut()?.insert(id, outbox);
        Some(Self(shared, id))
    }
}

impl<S> Drop for Listed<'_, S> {
    fn drop(&mut self) {
        if let Some(outboxes) = self.0.outboxes().as_mut() {
            outboxes.remove(&self.1);
        }
    }
}

/// A client the service knows. It hears that the client left even if it panicked itself.
struct Member<'a, S: Service> {
    service: &'a S,
    peer: Arc<Peer>,
    why: Left,
}

impl<'a, S: Service> Member<'a, S> {
    fn join(service: &'a S, peer: Arc<Peer>) -> Self {
        let member = Self {
            service,
            peer,
            why: Left::Broken(WireError::Unexpected("the service failed")),
        };
        service.joined(&member.peer);
        member
    }
}

impl<S: Service> Drop for Member<'_, S> {
    fn drop(&mut self) {
        self.peer.sender.disconnect();
        // A second panic while the first one unwinds would end the whole manager.
        let left = AssertUnwindSafe(|| self.service.left(&self.peer, &self.why));
        if catch_unwind(left).is_err() {
            warn!("The chat manager failed to say goodbye to a client");
        }
    }
}

struct ManagerSide<'a, S: Service> {
    shared: &'a Shared<S>,
    is_newer: bool,
    inbox: Mutex<Inbox>,
    /// The client wants to take over.
    asked: Notify,
    outbox: &'a Outbox,
    member: Option<Member<'a, S>>,
}

impl<S: Service> ManagerSide<'_, S> {
    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells a client that wants to take over what it waits for, whenever that changes.
    async fn report_work(&self) {
        self.asked.notified().await;
        let mut work = self.shared.jobs.changes();
        loop {
            match encode(&Frame::Waiting(self.shared.jobs.report())) {
                Ok(report) => self.outbox.report(report),
                Err(err) => warn!(%err, "Could not report the work of the chat manager"),
            }
            if work.changed().await.is_err() {
                return;
            }
        }
    }
}

impl<S: Service> ManagerSide<'_, S> {
    fn hear(&self, frame: Frame) -> Result<(), WireError> {
        match (frame, &self.member) {
            (Frame::Message { body, attachments }, Some(member)) => {
                let message = self.inbox().message(body, attachments)?;
                member.service.message(&member.peer, message);
            }
            (
                Frame::Piece {
                    message,
                    attachment,
                    data,
                },
                Some(_),
            ) => self.inbox().piece(message, attachment, &data)?,
            (Frame::Message { .. } | Frame::Piece { .. }, None) => {
                return Err(WireError::Unexpected("the versions do not fit"));
            }
            (Frame::Hello(_), _) => return Err(WireError::Unexpected("a second greeting")),
            (Frame::HandOver | Frame::TakeOver | Frame::StopWork, _) if !self.is_newer => {
                self.outbox.end(Some(Bye::NotNewer));
            }
            (Frame::HandOver, _) => self.asked.notify_one(),
            (Frame::TakeOver, _) => self.shared.take_over.notify_one(),
            (Frame::StopWork, _) => self.shared.service.stop_work(),
            (Frame::Waiting(_) | Frame::Bye { .. } | Frame::Unknown, _) => {}
        }
        Ok(())
    }
}

impl<S: Service> Listener for ManagerSide<'_, S> {
    fn heard(&self, frame: Frame) -> impl Future<Output = Result<(), WireError>> + Send {
        ready(self.hear(frame))
    }

    fn room(&self) -> impl Future<Output = ()> + Send {
        if let Some(member) = &self.member {
            member.service.room(&member.peer);
        }
        ready(())
    }
}
