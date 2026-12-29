//! The thread the chat logic runs on.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime};

use creso_chats_client::line::{LineError, Outgoing};
use creso_chats_client::protocol::{FromLogic, ToLogic};
use creso_manager::{Manager, Peer, Work, WorkGuard};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::{JoinHandle, LocalSet};
use tracing::warn;

use super::freed::{self, Freed};
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::clients::{self, ClientId};
use crate::context::{Background, Executor, JobHandle, LocalFuture, SendFuture};
use crate::program::{Program, Surroundings};

/// How soon the manager notices that an agent started or stopped to work.
const WORK_PAUSE: Duration = Duration::from_millis(500);

/// Something that happened on a connection, by the number of the connection.
pub(super) enum Event {
    Joined(Arc<Peer>),
    Said(u64, Box<ToLogic>),
    /// What waits can be sent.
    Room(u64),
    Left(u64),
    /// Save everything and end.
    End,
}

/// The chat logic with its connections.
pub(super) struct Logic {
    program: Program,
    around: Rc<Around>,
    clients: HashMap<u64, ClientId>,
    freed: Rc<Freed>,
}

impl Logic {
    /// Runs the logic on a thread of its own. `finished` closes when it is done.
    pub(super) fn start(
        manager: Manager,
        release: fn(),
        mut events: UnboundedReceiver<Event>,
        finished: mpsc::Sender<()>,
    ) -> io::Result<()> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .thread_name("creso-chats-work")
            .build()?;
        std::thread::Builder::new()
            .name(String::from("creso-chats"))
            .spawn(move || {
                let _crash = EndWithPanic;
                LocalSet::new().block_on(&runtime, async {
                    let mut logic = Self::new(manager, release, runtime.handle().clone());
                    while let Some(event) = events.recv().await {
                        if !logic.hear(event) {
                            break;
                        }
                    }
                });
                // Something may still read from a program that does not answer.
                runtime.shutdown_background();
                drop(finished);
            })
            .map(drop)
    }

    fn new(manager: Manager, release: fn(), handle: Handle) -> Self {
        let around = Rc::new(Around {
            handle,
            lines: RefCell::default(),
            work: Rc::new(Working {
                manager,
                program: RefCell::new(None),
                looks: Cell::new(false),
                guards: RefCell::default(),
            }),
        });
        let program = Program::new(Rc::clone(&around) as Rc<dyn Surroundings>);
        around.work.program.replace(Some(program.clone()));
        program.update(|cx| {
            SharedCliState::init(cx);
            AgentRegistry::init(cx);
        });
        Self {
            program,
            around,
            clients: HashMap::new(),
            freed: Freed::new(release),
        }
    }

    /// Returns whether the logic goes on.
    fn hear(&mut self, event: Event) -> bool {
        match event {
            Event::Joined(peer) => {
                let number = peer.id();
                let line = Line {
                    outgoing: Outgoing::new(peer.sender().clone()),
                    peer,
                };
                // Nothing is delivered inside the call.
                let (program, around) = (&self.program, &self.around);
                let client = program.update(|cx| {
                    let client = clients::connect(cx);
                    around.lines.borrow_mut().insert(client, line);
                    client
                });
                self.clients.insert(number, client);
            }
            Event::Said(number, message) => {
                if let Some(client) = self.clients.get(&number).copied() {
                    if freed::needs_much(&message) {
                        self.freed.release_soon(&self.around.handle);
                    }
                    let connected = self.program.update(|cx| {
                        clients::receive(client, *message, cx);
                        clients::is_connected(client, cx)
                    });
                    if !connected {
                        self.around.hang_up(client);
                    }
                }
            }
            Event::Room(number) => {
                if let Some(client) = self.clients.get(&number) {
                    self.around.with_line(*client, Outgoing::flush);
                }
            }
            Event::Left(number) => {
                if let Some(client) = self.clients.remove(&number) {
                    self.around.lines.borrow_mut().remove(&client);
                    self.program.update(|cx| clients::disconnect(client, cx));
                    self.freed.release_soon(&self.around.handle);
                }
            }
            Event::End => {
                self.program.update(AgentRegistry::shutdown_all);
                return false;
            }
        }
        true
    }
}

/// A chat logic that panicked has lost its state. The process ends, so that the editors start a
/// new manager, which reads the saved chats.
struct EndWithPanic;

impl Drop for EndWithPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            std::process::abort();
        }
    }
}

/// Runs `future` on this thread. The runtime would only drop one that panics.
pub(super) fn run_here(future: impl Future<Output = ()> + 'static) -> JoinHandle<()> {
    tokio::task::spawn_local(async move {
        let _crash = EndWithPanic;
        future.await;
    })
}

struct Line {
    peer: Arc<Peer>,
    outgoing: Outgoing,
}

/// What the thread gives the logic.
struct Around {
    handle: Handle,
    lines: RefCell<HashMap<ClientId, Line>>,
    work: Rc<Working>,
}

impl Around {
    fn with_line(
        &self,
        client: ClientId,
        action: impl FnOnce(&mut Outgoing) -> Result<(), LineError>,
    ) {
        let mut lines = self.lines.borrow_mut();
        let Some(line) = lines.get_mut(&client) else {
            return;
        };
        if let Err(error) = action(&mut line.outgoing) {
            if matches!(error, LineError::Unsayable(_)) {
                // Only a path that is no text cannot be sent, and editors send none.
                warn!(%error, "Left out a message to an editor");
                return;
            }
            if !matches!(error, LineError::Closed) {
                warn!(%error, "Ending the connection to an editor");
            }
            // That it left follows.
            line.peer.sender().disconnect();
        }
    }

    fn hang_up(&self, client: ClientId) {
        if let Some(line) = self.lines.borrow().get(&client) {
            line.peer.sender().disconnect();
        }
    }
}

impl Surroundings for Around {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn time(&self) -> SystemTime {
        SystemTime::now()
    }

    fn executor(&self) -> Executor {
        Executor::new(Threads(self.handle.clone()))
    }

    fn spawn_local(&self, future: LocalFuture) -> Box<dyn JobHandle> {
        Box::new(LocalJob(Some(run_here(future))))
    }

    fn deliver(&self, client: ClientId, message: FromLogic) {
        self.with_line(client, |line| line.send(&message));
        self.work.look_soon();
    }
}

/// Tells the manager which chats work, so that a newer version waits before it takes over.
struct Working {
    manager: Manager,
    program: RefCell<Option<Program>>,
    /// A look is on its way.
    looks: Cell<bool>,
    guards: RefCell<BTreeMap<String, WorkGuard>>,
}

impl Working {
    /// Looks after a change, and not more often than needed.
    fn look_soon(self: &Rc<Self>) {
        if self.looks.replace(true) {
            return;
        }
        let working = Rc::clone(self);
        run_here(async move {
            tokio::time::sleep(WORK_PAUSE).await;
            working.looks.set(false);
            working.look();
        });
    }

    fn look(&self) {
        let Some(program) = self.program.borrow().clone() else {
            return;
        };
        let busy = program.update(|cx| {
            let registry = cx.try_global::<AgentRegistry>();
            registry.map_or_default(AgentRegistry::busy_chats)
        });
        let mut guards = self.guards.borrow_mut();
        guards.retain(|chat, _| busy.contains_key(chat));
        for (chat, title) in busy {
            if !guards.contains_key(&chat)
                && let Ok(guard) = self.manager.begin_work(Work::new("answer", &title))
            {
                guards.insert(chat, guard);
            }
        }
    }
}

struct LocalJob(Option<JoinHandle<()>>);

impl JobHandle for LocalJob {
    fn detach(mut self: Box<Self>) {
        self.0 = None;
    }
}

impl Drop for LocalJob {
    fn drop(&mut self) {
        if let Some(job) = &self.0 {
            job.abort();
        }
    }
}

/// Background work. It may block, so every step takes a thread that is free, or a new one.
/// Threads without work end after a while.
struct Threads(Handle);

impl Background for Threads {
    fn spawn(&self, future: SendFuture) -> Box<dyn JobHandle> {
        let handle = self.0.clone();
        let (runnable, task) = async_task::spawn(future, move |step: async_task::Runnable| {
            handle.spawn_blocking(move || {
                let _crash = EndWithPanic;
                step.run();
            });
        });
        runnable.schedule();
        Box::new(BackgroundJob(task))
    }

    fn timer(&self, delay: Duration) -> SendFuture {
        let _runtime = self.0.enter();
        Box::pin(tokio::time::sleep(delay))
    }
}

/// Dropping the task inside stops the work.
struct BackgroundJob(async_task::Task<()>);

impl JobHandle for BackgroundJob {
    fn detach(self: Box<Self>) {
        self.0.detach();
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    const PANICS: &str = "CRESO_TEST_PANICS_IN";

    /// Only useful when [`a_panic_anywhere_ends_the_program`] starts it.
    #[test]
    #[expect(clippy::panic, reason = "this is about panics")]
    fn panics_when_told() -> Result<(), Box<dyn std::error::Error>> {
        let Ok(place) = std::env::var(PANICS) else {
            return Ok(());
        };
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        LocalSet::new().block_on(&runtime, async {
            if place == "here" {
                drop(run_here(async { panic!("on purpose") }).await);
            } else {
                let executor = Executor::new(Threads(Handle::current()));
                executor.spawn(async { panic!("on purpose") }).detach();
                tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_secs(5))).await?;
            }
            // Not reached.
            Ok(())
        })
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "a test may wait for a process")]
    fn a_panic_anywhere_ends_the_program() -> Result<(), Box<dyn std::error::Error>> {
        for place in ["here", "elsewhere"] {
            let ended = Command::new(std::env::current_exe()?)
                .args(["--exact", "manager::thread::tests::panics_when_told"])
                .env(PANICS, place)
                .output()?;
            // A test that fails ends with 101.
            let code = ended.status.code();
            assert!(
                !ended.status.success() && code != Some(101),
                "{place}: {code:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn work_that_blocks_does_not_stop_other_work() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        runtime.block_on(async {
            let executor = Executor::new(Threads(Handle::current()));
            let (release, blocked) = mpsc::channel::<()>();
            let blocks = executor.spawn(async move { blocked.recv().is_err() });
            let inner = executor.clone();
            let other = executor.spawn(async move {
                inner.timer(Duration::from_millis(5)).await;
                7
            });
            assert_eq!(other.await, 7);
            drop(release);
            assert!(blocks.await);

            let ran = Arc::new(AtomicBool::new(false));
            let (late, flag) = (executor.timer(Duration::from_millis(20)), Arc::clone(&ran));
            drop(executor.spawn(async move {
                late.await;
                flag.store(true, Ordering::Release);
            }));
            executor.timer(Duration::from_millis(60)).await;
            assert!(!ran.load(Ordering::Acquire), "dropped work goes on");
        });
        Ok(())
    }
}
