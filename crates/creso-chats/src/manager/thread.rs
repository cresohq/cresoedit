//! The thread the chat logic runs on.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime};

use creso_chats_client::line::{LineError, Outgoing};
use creso_chats_client::protocol::{FromLogic, ToLogic};
use creso_manager::{Manager, MayEnd, Peer, StayGuard};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::{JoinHandle, LocalSet};
use tracing::warn;

use super::Parts;
use super::freed::{self, Freed};
use super::reasons::{WaitingFile, Working};
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::clients::{self, ClientId};
use crate::context::{Background, Executor, JobHandle, LocalFuture, SendFuture};
use crate::editors::ForNext;
use crate::history;
use crate::phone::Phone;
use crate::program::{Program, Surroundings};
use crate::tools::Tools;

/// How long the end waits for a client that does not take its answers.
const ANSWER_LIMIT: Duration = Duration::from_secs(2);
const ANSWER_PAUSE: Duration = Duration::from_millis(2);

/// Something that happened on a connection, by the number of the connection.
pub(super) enum Event {
    /// The manager stays until it was looked at what the client leaves behind.
    Joined(Arc<Peer>, Option<StayGuard>),
    Said(u64, Box<ToLogic>),
    /// What waits can be sent.
    Room(u64),
    Left(u64),
    /// Whether a new version waits to take over.
    ChangeWaits(bool),
    /// A newer program does not want to wait.
    StopWork,
    /// The manager wants to end.
    MayEnd(MayEnd),
    /// Save everything, say what the next manager should know, and end.
    End {
        /// The next manager starts at once.
        follows: bool,
        next: mpsc::Sender<Vec<u8>>,
    },
}

/// The chat logic with its connections.
pub(super) struct Logic {
    program: Program,
    around: Rc<Around>,
    clients: HashMap<u64, (ClientId, Option<StayGuard>)>,
    freed: Rc<Freed>,
    /// What waited when the manager before this one ended goes on.
    resumed: bool,
    /// Nothing begins any more: [`Event::End`] follows.
    ends: Rc<Cell<bool>>,
}

impl Logic {
    /// Runs the logic on a thread of its own. `finished` closes when it is done.
    pub(super) fn start(
        manager: Manager,
        (folder, before): (PathBuf, Vec<u8>),
        parts: Parts,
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
                    let mut logic =
                        Self::new(manager, &folder, &before, parts, runtime.handle().clone());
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

    fn new(manager: Manager, folder: &Path, before: &[u8], parts: Parts, handle: Handle) -> Self {
        let around = Rc::new(Around {
            handle,
            lines: RefCell::default(),
            work: Working::new(manager, WaitingFile::in_folder(folder), parts.asks),
        });
        let program = Program::new(Rc::clone(&around) as Rc<dyn Surroundings>);
        program.update(|cx| {
            SharedCliState::init(cx);
            AgentRegistry::init(cx);
            Phone::init(parts.icons, cx);
            Tools::init(cx);
        });
        let known = ForNext::read(before).is_some_and(|before| {
            program.update(|cx| cx.editors_from_before(before));
            true
        });
        around.work.program.replace(Some(program.clone()));
        let mut logic = Self {
            program,
            around,
            clients: HashMap::new(),
            freed: Freed::new(parts.release),
            resumed: false,
            ends: Rc::default(),
        };
        if known {
            logic.resume_waiting();
        }
        logic
    }

    /// Goes on with what waited, once an editor told which accounts there are.
    fn resume_waiting(&mut self) {
        if !self.resumed && self.program.update(|cx| cx.profiles().is_some()) {
            self.resumed = true;
            let waiting = self.around.work.file.read();
            self.program.update(|cx| {
                cx.phones_after_crash(waiting.phones(creso_manager::computer_start));
                AgentRegistry::resume_waiting(waiting, cx);
            });
            self.around.work.keeps_waiting.set(false);
        }
    }

    /// Returns whether the logic goes on.
    fn hear(&mut self, event: Event) -> bool {
        match event {
            Event::Joined(peer, stay) => {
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
                self.clients.insert(number, (client, stay));
            }
            // Its editor hears no answer and asks the next manager.
            Event::Said(..) if self.ends.get() => {}
            Event::Said(number, message) => {
                if let Some((client, _)) = self.clients.get(&number) {
                    let client = *client;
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
                    self.resume_waiting();
                }
            }
            Event::Room(number) => {
                if let Some((client, _)) = self.clients.get(&number) {
                    self.around.with_line(*client, Outgoing::flush);
                }
            }
            Event::Left(number) => {
                if let Some((client, stay)) = self.clients.remove(&number) {
                    self.around.lines.borrow_mut().remove(&client);
                    self.program.update(|cx| clients::disconnect(client, cx));
                    self.around.work.look();
                    drop(stay);
                    self.freed.release_soon(&self.around.handle);
                }
            }
            Event::ChangeWaits(waits) => {
                self.program
                    .update(|cx| AgentRegistry::set_change_waits(waits, cx));
            }
            Event::StopWork => self.program.update(AgentRegistry::stop_all_work),
            Event::MayEnd(ask) => {
                let (program, work) = (self.program.clone(), Rc::clone(&self.around.work));
                let ends = Rc::clone(&self.ends);
                run_here(async move {
                    // Whoever hears no answer would do it once more.
                    let limit = Instant::now() + ANSWER_LIMIT;
                    while program.update(|cx| clients::is_answering(cx)) && Instant::now() < limit {
                        tokio::time::sleep(ANSWER_PAUSE).await;
                    }
                    work.look();
                    ends.set(ask.decide());
                    if ends.get() {
                        program.update(|cx| {
                            AgentRegistry::hold_everything(cx);
                            Phone::pause(cx);
                        });
                    }
                });
            }
            Event::End { follows, next } => {
                // First, so that nothing new arrives, and what did is noted.
                let sent = self.program.update(|cx| {
                    AgentRegistry::hold_everything(cx);
                    Phone::finish(cx)
                });
                self.around.work.end(follows);
                let state = self.program.update(|cx| {
                    Tools::finish(cx);
                    let mut state = cx.editors_for_next();
                    if let Some(state) = &mut state {
                        state.sent = sent;
                    }
                    AgentRegistry::shutdown_all(cx);
                    // The next manager goes on with them.
                    if !follows {
                        cx.end_all_hosts();
                    }
                    history::finish(cx);
                    state
                });
                // Nobody waits for it when the process ends in a hurry.
                let _ = next.send(state.map_or_default(|state| state.write()));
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
    }

    fn acted(&self) {
        self.work.look_soon();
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
