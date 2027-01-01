//! The computers and streams that Kotlin holds numbers of.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use creso_smart::{
    Access, Event, Invitation, Invited, LineError, Newcomer, OnDemand, PairingError, Path,
    classify_address, networks,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, ReadHalf, WriteHalf};
use tokio::runtime::Runtime;
use tokio::sync::{Mutex, mpsc, watch};

/// A connection without use ends after this long. The sheet with all computers asks each every 5 seconds.
const UNUSED: Duration = Duration::from_secs(20);

/// What Kotlin throws.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[cfg(target_os = "android")]
    #[error(transparent)]
    Jni(#[from] jni::errors::Error),
    /// The computer removed this phone.
    #[error("the computer does not know this phone")]
    NotPaired,
    #[error("{0}")]
    Io(String),
}

impl From<LineError> for Error {
    fn from(error: LineError) -> Self {
        match error {
            LineError::NotPaired => Self::NotPaired,
            error => Self::Io(error.to_string()),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

fn closed() -> Error {
    Error::Io("closed".into())
}

/// It starts with the first computer of Smart Connect and does nothing while there is no connection.
static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("smart-connect")
        .enable_all()
        .build()
});

fn runtime() -> Result<&'static Runtime, Error> {
    RUNTIME
        .as_ref()
        .map_err(|error| Error::Io(error.to_string()))
}

/// What Kotlin holds numbers of.
struct Table<T>(LazyLock<StdMutex<HashMap<i64, Arc<T>>>>);

static NEXT: AtomicI64 = AtomicI64::new(1);

impl<T> Table<T> {
    const fn new() -> Self {
        Self(LazyLock::new(StdMutex::default))
    }

    fn add(&self, value: T) -> i64 {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(id, Arc::new(value));
        id
    }

    fn get(&self, id: i64) -> Result<Arc<T>, Error> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(&id).cloned().ok_or_else(closed)
    }

    fn take(&self, id: i64) -> Option<Arc<T>> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(&id)
    }
}

struct Computer {
    way: OnDemand,
    events: Mutex<mpsc::UnboundedReceiver<Event>>,
    gone: watch::Sender<bool>,
}

struct Stream {
    computer: Arc<Computer>,
    reads: Mutex<Option<ReadHalf<creso_smart::Used>>>,
    writes: Mutex<Option<WriteHalf<creso_smart::Used>>>,
    gone: watch::Sender<bool>,
}

static COMPUTERS: Table<Computer> = Table::new();
static STREAMS: Table<Stream> = Table::new();

async fn is_gone(gone: &watch::Sender<bool>) {
    let mut gone = gone.subscribe();
    // The sender is there as long as this waits.
    let _known = gone.wait_for(|gone| *gone).await;
}

/// Pairs the phone, which calls itself `client_id` everywhere. The answer is
/// `{"access", "computer", "host_id", "connects"}`, or `{"problem"}`.
pub fn pair(invitation: &str, label: &str, client_id: Option<&str>) -> Result<String, Error> {
    let paired = runtime()?.block_on(async {
        let invitation = Invitation::read(invitation)?;
        let newcomer = Newcomer {
            label,
            client_id,
            kind: "phone",
        };
        Access::pair(&invitation, newcomer).await
    });
    Ok(match paired {
        Ok(Invited {
            access,
            host_id,
            connects,
        }) => json!({
            "access": access.expose(),
            "computer": access.computer(),
            "host_id": host_id,
            "connects": connects,
        }),
        Err(error) => {
            let problem = match &error {
                PairingError::Invitation(_) => "damaged",
                PairingError::Used => "used",
                PairingError::TooOften => "too_often",
                PairingError::Answer => "not_understood",
                PairingError::NotReachable(_) => "not_reachable",
            };
            json!({ "problem": problem })
        }
    }
    .to_string())
}

/// The name of the relay in an invitation, or `None` when it is none.
pub fn relay_of(invitation: &str) -> Option<String> {
    Some(Invitation::read(invitation).ok()?.relay.name())
}

pub fn sign_out(access: &str) -> Result<bool, Error> {
    match Access::read(access) {
        Some(access) => Ok(runtime()?.block_on(access.sign_out())),
        // Nothing can sign in with this any more.
        None => Ok(true),
    }
}

pub fn open(access: &str) -> Result<i64, Error> {
    let access = Access::read(access).ok_or_else(|| Error::Io("the access is damaged".into()))?;
    let (way, events) = OnDemand::new(access, UNUSED);
    Ok(COMPUTERS.add(Computer {
        way,
        events: Mutex::new(events),
        gone: watch::Sender::new(false),
    }))
}

/// Waits for the next change: `{"path", "relay"}` or `{"access"}`. `None` after the computer was released.
pub fn next_event(computer: i64) -> Result<Option<String>, Error> {
    let Ok(computer) = COMPUTERS.get(computer) else {
        return Ok(None);
    };
    let event = runtime()?.block_on(async {
        let mut events = computer.events.lock().await;
        tokio::select! {
            event = events.recv() => event,
            () = is_gone(&computer.gone) => None,
        }
    });
    Ok(event.map(|event| match event {
        Event::Path(path) => path_json(path.as_ref()).to_string(),
        Event::Renewed(access) => json!({ "access": access.expose() }).to_string(),
    }))
}

fn path_json(path: Option<&Path>) -> Value {
    match path {
        None => json!({ "path": null }),
        Some(Path::Lan) => json!({ "path": "lan" }),
        Some(Path::Tailscale) => json!({ "path": "tailscale" }),
        Some(Path::Direct) => json!({ "path": "direct" }),
        Some(Path::Internet) => json!({ "path": "internet" }),
        Some(Path::Relay(name)) => json!({ "path": "relay", "relay": name }),
    }
}

/// How the phone reaches the IP address the user gave: `lan`, `tailscale`, `direct`, or `internet`.
pub fn path_to(address: &str) -> Result<Option<String>, Error> {
    let Ok(address) = address.parse() else {
        return Ok(None);
    };
    let path = runtime()?.block_on(async { classify_address(address, &networks().await) });
    let path = path_json(Some(&path));
    Ok(path.get("path").and_then(Value::as_str).map(str::to_owned))
}

pub fn use_only_relay(computer: i64, only_relay: bool) -> Result<(), Error> {
    let computer = COMPUTERS.get(computer)?;
    runtime()?.block_on(computer.way.use_only_relay(only_relay));
    Ok(())
}

pub fn network_changed(computer: i64) -> Result<(), Error> {
    let computer = COMPUTERS.get(computer)?;
    runtime()?.block_on(computer.way.network_changed());
    Ok(())
}

/// Ends the connection when nobody uses it, without waiting. After iOS held the app, it only looks as if it were there.
#[cfg(not(target_os = "android"))]
pub fn close_unused(computer: i64) -> Result<(), Error> {
    let computer = COMPUTERS.get(computer)?;
    let _runtime = runtime()?.enter();
    computer.way.close_unused();
    Ok(())
}

pub fn release(computer: i64) -> Result<(), Error> {
    if let Some(computer) = COMPUTERS.take(computer) {
        computer.gone.send_replace(true);
        runtime()?.spawn(async move { computer.way.close().await });
    }
    Ok(())
}

/// A stream that is not connected yet, so that it can be ended while it connects.
pub fn stream(computer: i64) -> Result<i64, Error> {
    Ok(STREAMS.add(Stream {
        computer: COMPUTERS.get(computer)?,
        reads: Mutex::new(None),
        writes: Mutex::new(None),
        gone: watch::Sender::new(false),
    }))
}

pub fn connect(stream: i64) -> Result<(), Error> {
    let stream = STREAMS.get(stream)?;
    runtime()?.block_on(async {
        let connected = tokio::select! {
            connected = stream.computer.way.stream() => connected?,
            () = is_gone(&stream.gone) => return Err(closed()),
        };
        let (reads, writes) = tokio::io::split(connected);
        *stream.reads.lock().await = Some(reads);
        *stream.writes.lock().await = Some(writes);
        Ok(())
    })
}

/// What came of a try to read.
pub enum Read {
    Bytes(usize),
    End,
    TimedOut,
}

/// Waits for bytes, for ever with a `within` of 0.
pub fn read(stream: i64, buffer: &mut [u8], within: Duration) -> Result<Read, Error> {
    let stream = STREAMS.get(stream)?;
    runtime()?.block_on(async {
        let mut reads = stream.reads.lock().await;
        let reads = reads.as_mut().ok_or_else(closed)?;
        let too_late = async {
            if within.is_zero() {
                std::future::pending().await
            } else {
                tokio::time::sleep(within).await;
            }
        };
        tokio::select! {
            count = reads.read(buffer) => Ok(match count? {
                0 => Read::End,
                count => Read::Bytes(count),
            }),
            () = is_gone(&stream.gone) => Err(closed()),
            () = too_late => Ok(Read::TimedOut),
        }
    })
}

pub fn write(stream: i64, bytes: &[u8]) -> Result<(), Error> {
    let stream = STREAMS.get(stream)?;
    runtime()?.block_on(async {
        let mut writes = stream.writes.lock().await;
        let writes = writes.as_mut().ok_or_else(closed)?;
        tokio::select! {
            written = writes.write_all(bytes) => Ok(written?),
            () = is_gone(&stream.gone) => Err(closed()),
        }
    })
}

/// Ends a stream and wakes whoever waits for it.
pub fn end(stream: i64) {
    if let Some(stream) = STREAMS.take(stream) {
        stream.gone.send_replace(true);
    }
}
