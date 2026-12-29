//! The connection to another computer, on a thread of its own.
//!
//! It comes back by itself after it was lost. What the other computer did not get is sent again
//! then, and never twice: every message has a number, and the other computer names the last one
//! it got. While it cannot be reached, only what was on its way waits; everything else is refused
//! at once, so that the user keeps it.

mod open;
#[cfg(test)]
mod tests;

use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_channel::{Receiver, Sender};
use creso_remote::{
    CLOSE_CODE_REVOKED, COMPUTER_ROUTE, MOST_COMPUTER_BYTES, MOST_PART_BYTES, MessageParts,
    message_parts,
};
use futures_util::future::{Fuse, FusedFuture as _};
use futures_util::stream::SplitSink;
use futures_util::{FutureExt as _, SinkExt as _, StreamExt as _};
use tokio::net::TcpStream;
use tokio::runtime::Builder;
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tracing::{debug, info, warn};

use super::{Address, Token};
use crate::away;
use crate::protocol::{
    Batch, Enters, FromComputer, SpokenVersion, ToComputer, ToLogic, Versions, Welcome,
};
use crate::words::ChatError;
use open::{Open, releases};

/// Connecting, and each answer until the first batch, take no longer than this.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);
/// The other computer sends a ping every ten seconds. After this silence it is gone.
const SILENCE_LIMIT: Duration = Duration::from_secs(35);
/// The pauses between attempts to connect; the last one stays.
const PAUSES: [Duration; 7] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_mins(1),
    Duration::from_mins(2),
    Duration::from_mins(5),
];
/// A connection that lasts this long is a good one.
const LASTS: Duration = Duration::from_secs(30);
/// The goodbye takes no longer than this.
const GOODBYE_WITHIN: Duration = Duration::from_secs(3);
/// The longest message a computer may send: the transcript of a long chat with images.
const MOST_BYTES: usize = 1024 * 1024 * 1024;

/// How things are with a computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ComputerState {
    /// It is being connected for the first time, or right after the connection was lost. What the
    /// user does waits a moment.
    #[default]
    Connecting,
    /// It may not know what is shown here, or not hear of it before.
    Connected,
    /// Nothing answers. Has what the system says. It is tried again by itself.
    NotReachable(String),
    /// One of the two needs an update before they understand each other.
    NeedsUpdate {
        /// This program is the older one.
        this: bool,
        /// The release of the other program, if it names one.
        release: Option<String>,
    },
    /// The other computer does not list this one any more. Only pairing again helps.
    Revoked,
}

/// What happens on the connection.
#[derive(Debug)]
pub enum ComputerEvent {
    State(ComputerState),
    Said(Batch),
    /// These requests have no other answer.
    Settled(Vec<(u64, Result<(), ChatError>)>),
}

/// The sending half. Dropping it ends the connection and its thread.
#[derive(Debug)]
pub struct ComputerLine {
    says: UnboundedSender<ToLogic>,
    /// Try now.
    now: Arc<Notify>,
}

impl ComputerLine {
    pub fn say(&self, message: ToLogic) {
        // After the pairing ended nobody listens, which was reported.
        let _ = self.says.send(message);
    }

    /// Does not wait for the next attempt to connect.
    pub fn try_now(&self) {
        self.now.notify_one();
    }
}

/// Connects to the computer `id` at `address`, and again whenever that is lost. Returns at once.
///
/// # Errors
/// When no thread can be started.
pub fn connect(
    id: &str,
    address: Address,
    token: Token,
) -> io::Result<(ComputerLine, Receiver<ComputerEvent>)> {
    let (says, said) = unbounded_channel();
    // The other computer sends only a few batches ahead, so this stays short.
    let (events, hears) = async_channel::unbounded();
    let now = Arc::<Notify>::default();
    let mut runner = Runner {
        id: id.to_owned(),
        address,
        token,
        said,
        events,
        now: Arc::clone(&now),
        session: unique_name(),
        got: 0,
        entered: false,
        open: Open::default(),
    };
    thread::Builder::new()
        .name(String::from("creso-computer"))
        .spawn(
            move || match Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime.block_on(runner.run()),
                Err(error) => {
                    warn!(%error, "Cannot connect to another computer");
                    runner.tell(ComputerEvent::State(ComputerState::NotReachable(
                        error.to_string(),
                    )));
                }
            },
        )?;
    Ok((ComputerLine { says, now }, hears))
}

/// A name nothing else has, on this computer.
#[must_use]
pub fn unique_name() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let last = LAST.fetch_add(1, Ordering::Relaxed);
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let nanos = since.map_or(0, |since| since.as_nanos());
    format!("{:x}x{nanos:x}x{last:x}", std::process::id())
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Why a connection ended, or did not start.
enum End {
    /// Nobody needs it any more.
    Dropped,
    Lost(String),
    Revoked,
    NeedsUpdate {
        this: bool,
        release: Option<String>,
    },
}

struct Runner {
    id: String,
    address: Address,
    token: Token,
    said: UnboundedReceiver<ToLogic>,
    events: Sender<ComputerEvent>,
    now: Arc<Notify>,
    /// Names what this program did so far.
    session: String,
    /// The last batch that arrived.
    got: u64,
    /// The other computer knew the session once.
    entered: bool,
    open: Open,
}

impl Runner {
    fn tell(&self, event: ComputerEvent) {
        // The program ends the connection right after it stops listening.
        let _ = self.events.try_send(event);
    }

    async fn run(&mut self) {
        let mut failed = 0_usize;
        loop {
            let mut was_there = false;
            let end = match self.enter().await {
                Ok((socket, welcome)) => {
                    let since = Instant::now();
                    was_there = true;
                    self.entered(&welcome);
                    let end = self.attend(socket).await;
                    // One that breaks at once again and again is not tried all the time.
                    failed = if since.elapsed() < LASTS {
                        failed.saturating_add(1)
                    } else {
                        0
                    };
                    end
                }
                Err(end) => {
                    failed = failed.saturating_add(1);
                    end
                }
            };
            let state = match end {
                End::Dropped => return,
                End::Lost(why) => {
                    debug!(%why, "No connection to another computer");
                    if was_there {
                        ComputerState::Connecting
                    } else {
                        ComputerState::NotReachable(why)
                    }
                }
                End::Revoked => {
                    info!("Another computer ended the pairing");
                    self.tell(ComputerEvent::State(ComputerState::Revoked));
                    self.settle(self.open.all(), &ChatError::ComputerNotReachable);
                    return;
                }
                End::NeedsUpdate { this, release } => ComputerState::NeedsUpdate { this, release },
            };
            let waits = state == ComputerState::Connecting;
            self.tell(ComputerEvent::State(state));
            if !waits {
                // They never left this computer, so the user can keep them.
                let unsent = self.open.take_unsent();
                self.settle(unsent, &ChatError::ComputerNotReachable);
            }
            let pause = PAUSES.get(failed.saturating_sub(1)).or(PAUSES.last());
            let pause = pause.copied().unwrap_or_default();
            if !self.pause(pause, waits).await {
                return;
            }
        }
    }

    fn settle(&self, requests: Vec<u64>, error: &ChatError) {
        if !requests.is_empty() {
            let settled = requests.into_iter();
            let settled = settled.map(|request| (request, Err(error.clone())));
            self.tell(ComputerEvent::Settled(settled.collect()));
        }
    }

    /// Waits until the next attempt. Returns `false` when nobody needs the connection any more.
    async fn pause(&mut self, pause: Duration, keeps: bool) -> bool {
        let end = Instant::now() + pause;
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(end) => return true,
                () = self.now.notified() => return true,
                message = self.said.recv() => match message {
                    None => return false,
                    Some(message) if keeps || releases(&message) => drop(self.open.add(message)),
                    Some(ToLogic::Request { number, .. }) => {
                        self.settle(vec![number], &ChatError::ComputerNotReachable);
                    }
                    Some(_) => {}
                },
            }
        }
    }

    /// Connects and says who this is. Whoever drops the connection meanwhile does not wait.
    async fn enter(&mut self) -> Result<(Socket, Welcome), End> {
        self.tell_connecting();
        let attempt = timeout(
            ANSWERS_WITHIN * 2,
            enter(&self.address, &self.token, self.enters()),
        );
        tokio::pin!(attempt);
        loop {
            tokio::select! {
                done = &mut attempt => {
                    return done.unwrap_or_else(|_| Err(End::Lost("no answer".to_owned())));
                }
                message = self.said.recv() => match message {
                    None => return Err(End::Dropped),
                    Some(message) => drop(self.open.add(message)),
                },
            }
        }
    }

    /// Only a first attempt says so: later ones would make the list flicker.
    fn tell_connecting(&self) {
        if self.got == 0 && !self.entered {
            self.tell(ComputerEvent::State(ComputerState::Connecting));
        }
    }

    fn enters(&self) -> Enters {
        Enters {
            version: SpokenVersion::own(),
            session: self.session.clone(),
            got: self.got,
            unanswered: self.open.sent_requests(),
        }
    }

    /// Takes over what became of the requests that had no answer.
    fn entered(&mut self, welcome: &Welcome) {
        if let Some(heard) = welcome.heard {
            self.open.arrived(heard);
        } else {
            self.got = 0;
            let settled = self.open.settle(&welcome.done);
            if !settled.is_empty() {
                self.tell(ComputerEvent::Settled(settled));
            }
        }
        self.entered = true;
        self.tell(ComputerEvent::State(ComputerState::Connected));
    }

    /// Passes messages both ways until the connection ends.
    async fn attend(&mut self, socket: Socket) -> End {
        let (tx, mut rx) = socket.split();
        let mut leaving = Leaving::default();
        for (n, says) in self.open.not_arrived() {
            self.send(n, says, &mut leaving);
        }
        self.open.all_sent();
        // It is sent while messages are read: when both sides only sent, both would wait for ever.
        let mut idle = None;
        let mut sending = pin!(Fuse::terminated());
        sending.set(send_part(tx, None).fuse());
        let mut parts = MessageParts::new(MOST_BYTES);
        let mut heard = Instant::now();
        loop {
            tokio::select! {
                biased;
                message = rx.next() => {
                    heard = Instant::now();
                    let text = match read(message) {
                        Ok(Some(text)) => text,
                        Ok(None) => continue,
                        Err(end) => return end,
                    };
                    match parts.take(&text) {
                        Ok(None) => {}
                        Ok(Some(message)) => {
                            if let Err(end) = self.hear(&message) {
                                return end;
                            }
                        }
                        Err(error) => return End::Lost(error.to_string()),
                    }
                }
                () = tokio::time::sleep_until(heard + SILENCE_LIMIT) => {
                    return End::Lost("no answer".to_owned());
                }
                message = self.said.recv() => {
                    let Some(message) = message else {
                        let goodbye = async {
                            let tx = match idle {
                                Some(tx) => tx,
                                None => sending.await?,
                            };
                            leave(tx, &mut leaving).await
                        };
                        if !matches!(timeout(GOODBYE_WITHIN, goodbye).await, Ok(Ok(()))) {
                            debug!("Another computer did not hear the goodbye");
                        }
                        return End::Dropped;
                    };
                    let n = self.open.add(message.clone());
                    self.send(n, message, &mut leaving);
                    self.open.all_sent();
                }
                sent = &mut sending, if !sending.is_terminated() => match sent {
                    Ok(tx) => idle = Some(tx),
                    Err(end) => return end,
                },
                () = std::future::ready(()), if idle.is_some() && !leaving.is_empty() => {
                    if let Some(tx) = idle.take() {
                        sending.set(send_part(tx, leaving.next()).fuse());
                    }
                }
            }
        }
    }

    /// Puts a message behind the ones that leave. One the other computer would not take is not sent
    /// at all: it would end every connection.
    fn send(&mut self, n: u64, message: ToLogic, leaving: &mut Leaving) {
        let request = match &message {
            ToLogic::Request { number, .. } => Some(*number),
            _ => None,
        };
        let says = away::message_there(message);
        if let Err(error) = leaving.add(&FromComputer::Says { n, says }) {
            self.open.forget(n);
            self.settle(request.into_iter().collect(), &error);
        }
    }

    /// Takes over a batch.
    fn hear(&mut self, message: &str) -> Result<(), End> {
        let message = serde_json::from_str(message).map_err(|error| {
            warn!(%error, "Another computer is not understood");
            End::Lost(error.to_string())
        })?;
        let ToComputer::Changes(batch) = message else {
            return Err(End::Lost("a second greeting".to_owned()));
        };
        self.got = batch.number;
        for reply in &batch.replies {
            self.open.answered(reply);
        }
        self.tell(ComputerEvent::Said(away::batch_here(&self.id, batch)));
        Ok(())
    }
}

/// The parts of the messages that go out, so that nothing else waits for a long one.
#[derive(Default)]
struct Leaving(std::collections::VecDeque<String>);

impl Leaving {
    fn add(&mut self, message: &FromComputer) -> Result<(), ChatError> {
        let text = serde_json::to_string(message).map_err(|error| {
            warn!(%error, "A message cannot be sent to another computer");
            ChatError::Message(error.to_string())
        })?;
        if text.len() > MOST_COMPUTER_BYTES {
            return Err(ChatError::TooLarge);
        }
        self.0.extend(message_parts(&text));
        Ok(())
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn next(&mut self) -> Option<String> {
        self.0.pop_front()
    }
}

type Outgoing = SplitSink<Socket, Message>;

/// Sends `part` and gives the connection back.
async fn send_part(mut tx: Outgoing, part: Option<String>) -> Result<Outgoing, End> {
    let Some(part) = part else {
        return Ok(tx);
    };
    match timeout(SILENCE_LIMIT, tx.send(Message::text(part))).await {
        Ok(Ok(())) => Ok(tx),
        Ok(Err(error)) => Err(ended(&error)),
        Err(_) => Err(End::Lost("no answer".to_owned())),
    }
}

/// Says goodbye, so that the other computer keeps nothing for this one.
async fn leave(mut tx: Outgoing, leaving: &mut Leaving) -> Result<(), End> {
    // Without it, the other computer notices the end a little later.
    let _ = leaving.add(&FromComputer::Leaves);
    let goodbye = async {
        for part in leaving.0.drain(..) {
            tx.send(Message::text(part)).await?;
        }
        tx.close().await
    };
    goodbye.await.map_err(|error| ended(&error))
}

/// The text of a message, if it is one.
fn read(message: Option<Result<Message, SocketError>>) -> Result<Option<String>, End> {
    match message {
        Some(Ok(Message::Text(text))) => Ok(Some(text.as_str().to_owned())),
        Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => Ok(None),
        Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == CLOSE_CODE_REVOKED => {
            Err(End::Revoked)
        }
        Some(Ok(Message::Close(_) | Message::Binary(_))) | None => {
            Err(End::Lost("the connection was closed".to_owned()))
        }
        Some(Err(error)) => Err(ended(&error)),
    }
}

/// What an error of the connection means. Never has the address or the token in it.
fn ended(error: &SocketError) -> End {
    let SocketError::Http(response) = error else {
        return End::Lost(error.to_string());
    };
    match response.status().as_u16() {
        401 => End::Revoked,
        // CresoEdit runs there, but does not know the route yet.
        200 | 400 | 404 | 405 | 426 => End::NeedsUpdate {
            this: false,
            release: None,
        },
        status => End::Lost(format!("HTTP {status}")),
    }
}

async fn enter(address: &Address, token: &Token, enters: Enters) -> Result<(Socket, Welcome), End> {
    let lost = |error: &dyn std::fmt::Display| End::Lost(error.to_string());
    let url = address.socket_url(COMPUTER_ROUTE);
    let mut request = url.into_client_request().map_err(|error| lost(&error))?;
    let mut bearer = HeaderValue::from_str(&token.header()).map_err(|error| lost(&error))?;
    bearer.set_sensitive(true);
    request.headers_mut().insert("Authorization", bearer);
    let connector = if address.is_encrypted() {
        // Reading the certificates of the system takes a moment, on a thread only for this.
        Connector::Rustls(super::pairing::tls().map_err(|error| lost(&error))?)
    } else {
        Connector::Plain
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MOST_PART_BYTES))
        .max_frame_size(Some(MOST_PART_BYTES));
    let connecting = tokio_tungstenite::connect_async_tls_with_config(
        request,
        Some(config),
        true,
        Some(connector),
    );
    let (mut socket, _) = timeout(ANSWERS_WITHIN, connecting)
        .await
        .map_err(|_| End::Lost("no answer".to_owned()))?
        .map_err(|error| ended(&error))?;
    let first =
        serde_json::to_string(&FromComputer::Enter(enters)).map_err(|error| lost(&error))?;
    for part in message_parts(&first) {
        let sent = socket.send(Message::text(part)).await;
        sent.map_err(|error| ended(&error))?;
    }
    let answer = timeout(ANSWERS_WITHIN, answer(&mut socket)).await;
    let answer = answer.map_err(|_| End::Lost("no answer".to_owned()))??;
    let Some(other) = SpokenVersion::read(&answer) else {
        return Err(End::NeedsUpdate {
            this: false,
            release: None,
        });
    };
    match SpokenVersion::own().fits(&other) {
        Versions::Same => {}
        versions => {
            return Err(End::NeedsUpdate {
                this: versions == Versions::ThisIsOlder,
                release: Some(other.release),
            });
        }
    }
    match serde_json::from_str(&answer) {
        Ok(ToComputer::Welcome(welcome)) => Ok((socket, welcome)),
        Ok(ToComputer::Changes(_)) => Err(End::Lost("no greeting".to_owned())),
        Err(error) => Err(lost(&error)),
    }
}

/// The first message of the other computer.
async fn answer(socket: &mut Socket) -> Result<String, End> {
    let mut parts = MessageParts::new(MOST_PART_BYTES);
    loop {
        let Some(part) = read(socket.next().await)? else {
            continue;
        };
        match parts.take(&part) {
            Ok(Some(answer)) => return Ok(answer),
            Ok(None) => {}
            Err(error) => return Err(End::Lost(error.to_string())),
        }
    }
}
