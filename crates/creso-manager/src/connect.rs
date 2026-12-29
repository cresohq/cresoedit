//! Finds the manager of this user or starts one, exactly one however many clients try at once.

use std::fs::File;
use std::io;
use std::process::ExitStatus;
use std::thread;
use std::time::Duration;

use thiserror::Error;
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, timeout};

use crate::client::{self, Client};
use crate::connection::{GREETING_LIMIT, greet};
use crate::endpoint::{self, Found, Stream};
use crate::greeting::{Fit, Greeting};
use crate::handover::Handover;
use crate::place::Place;
use crate::start::Launch;
use crate::wire::WireError;

/// How long a manager may take to start, with loading what it needs.
pub(crate) const START_LIMIT: Duration = Duration::from_secs(30);
/// Pause between two looks while a manager starts.
const PAUSE: Duration = Duration::from_millis(5);

/// Why there is no connection to the manager.
#[derive(Debug, Error)]
pub enum ConnectError {
    /// The folder, the locks, or the socket could not be used.
    #[error("chat manager: {0}")]
    Io(#[from] io::Error),
    /// The manager ended while it started.
    #[error("the chat manager did not start ({0})")]
    NotStarted(ExitStatus),
    /// There is a manager, but it does not answer.
    #[error("the chat manager does not answer")]
    NotAnswering,
    /// The program that listens belongs to another user.
    #[error("the chat manager belongs to another user")]
    OtherUser,
    /// The manager answered with something else than its greeting.
    #[error("the chat manager is not understood: {0}")]
    Broken(WireError),
    /// The manager is newer: this program needs the update.
    #[error("the chat manager ({}) is newer than this program", .0.release)]
    UpdateThisProgram(Greeting),
    /// The manager is older and has to hand over first: [`Connector::hand_over`].
    #[error("the chat manager ({}) is older than this program", .0.release)]
    ManagerOutdated(Greeting),
    /// Only a newer program can take over.
    #[error("the chat manager ({}) is not older than this program", .0.release)]
    NotNewer(Greeting),
}

/// Connects a program to the manager of this user.
#[derive(Debug, Clone)]
pub struct Connector {
    pub(crate) place: Place,
    pub(crate) greeting: Greeting,
    launch: Launch,
}

/// What a look at the place found.
enum Look {
    Greeted(Stream, Greeting),
    Nobody,
    Busy,
}

impl Connector {
    /// `greeting` is what the program says about itself, `launch` starts the manager if there is
    /// none.
    #[must_use]
    pub const fn new(place: Place, greeting: Greeting, launch: Launch) -> Self {
        Self {
            place,
            greeting,
            launch,
        }
    }

    /// Connects to the manager and starts it if there is none. Blocks until it answers.
    ///
    /// # Errors
    /// When there is no manager in the end, or its version does not fit.
    pub fn connect(&self) -> Result<Client, ConnectError> {
        let connector = self.clone();
        let (sender, result) = oneshot::channel();
        on_own_thread(async move {
            match connector.establish(None).await {
                Ok((stream, manager)) => {
                    let (client, line) = client::open(stream, manager);
                    // Nobody waits anymore: the dropped client ends the connection.
                    let _ = sender.send(Ok(client));
                    line.run().await;
                }
                Err(err) => {
                    let _ = sender.send(Err(err));
                }
            }
        })?;
        result
            .blocking_recv()
            .unwrap_or(Err(ConnectError::NotAnswering))
    }

    /// Asks an older manager to hand over to this program as soon as nothing works, and starts a
    /// new one then. Other connections of this program stay usable until that moment.
    ///
    /// # Errors
    /// When the thread for it cannot be started.
    pub fn hand_over(&self) -> io::Result<Handover> {
        Handover::start(self.clone())
    }

    /// Finds or starts a manager that fits. `starting` is the lock of the client that starts it,
    /// if this one has it already.
    pub(crate) async fn establish(
        &self,
        mut starting: Option<File>,
    ) -> Result<(Stream, Greeting), ConnectError> {
        self.place.prepare()?;
        let deadline = Instant::now() + START_LIMIT;
        let mut started = None;
        loop {
            match self.look().await? {
                Look::Greeted(stream, manager) => {
                    return match self.greeting.fit(&manager) {
                        Fit::Same => Ok((stream, manager)),
                        Fit::ThisIsOlder => Err(ConnectError::UpdateThisProgram(manager)),
                        Fit::OtherIsOlder => Err(ConnectError::ManagerOutdated(manager)),
                    };
                }
                Look::Busy => {}
                Look::Nobody => match &started {
                    None if starting.is_some() => started = Some(self.launch.start()?),
                    None => {
                        starting = self.place.lock_start()?;
                        if starting.is_some() {
                            // The one who had it may have started a manager since the last look.
                            continue;
                        }
                    }
                    Some(manager) => match manager.ended() {
                        // Another client came and went before this one looked again.
                        Some(status) if status.success() => started = None,
                        Some(status) => return Err(ConnectError::NotStarted(status)),
                        None => {}
                    },
                },
            }
            if Instant::now() >= deadline {
                return Err(ConnectError::NotAnswering);
            }
            sleep(PAUSE).await;
        }
    }

    /// Whoever listens at the moment, whatever its version.
    pub(crate) async fn manager(&self) -> Result<Option<(Stream, Greeting)>, ConnectError> {
        self.place.prepare()?;
        let deadline = Instant::now() + GREETING_LIMIT;
        loop {
            match self.look().await? {
                Look::Greeted(stream, manager) => return Ok(Some((stream, manager))),
                Look::Nobody => return Ok(None),
                Look::Busy if Instant::now() >= deadline => return Err(ConnectError::NotAnswering),
                Look::Busy => sleep(PAUSE).await,
            }
        }
    }

    /// Takes the lock of the client that starts a manager, waiting for the one who has it.
    pub(crate) async fn lock_start(&self) -> Result<File, ConnectError> {
        let deadline = Instant::now() + START_LIMIT;
        loop {
            if let Some(lock) = self.place.lock_start()? {
                return Ok(lock);
            }
            if Instant::now() >= deadline {
                return Err(ConnectError::NotAnswering);
            }
            sleep(PAUSE).await;
        }
    }

    async fn look(&self) -> Result<Look, ConnectError> {
        let mut stream = match endpoint::connect(&self.place).await? {
            Found::Manager(stream) => stream,
            Found::Nobody => return Ok(Look::Nobody),
            Found::Busy => return Ok(Look::Busy),
        };
        match endpoint::same_user(&stream) {
            Ok(true) => {}
            Ok(false) => return Err(ConnectError::OtherUser),
            // It is gone already.
            Err(_) => return Ok(Look::Nobody),
        }
        match timeout(GREETING_LIMIT, greet(&mut stream, &self.greeting)).await {
            Ok(Ok(manager)) => Ok(Look::Greeted(stream, manager)),
            // It ended in this moment, before it said anything.
            Ok(Err(WireError::Io(_) | WireError::CutOff)) => Ok(Look::Nobody),
            Ok(Err(err)) => Err(ConnectError::Broken(err)),
            Err(_) => Err(ConnectError::NotAnswering),
        }
    }
}

/// Runs `task` on a thread with a runtime of its own; the caller may use any executor or none.
pub(crate) fn on_own_thread(task: impl Future<Output = ()> + Send + 'static) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    thread::Builder::new()
        .name(String::from("creso-manager-line"))
        .spawn(move || {
            runtime.block_on(task);
            // Windows may still wait for the other side to read, which must not keep this thread.
            runtime.shutdown_background();
        })
        .map(drop)
}
