//! A connection that is there while somebody uses it. A phone must not keep one open for an app that is not looked
//! at.

use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::time::sleep;

use crate::{Access, Line, LineError, Path, Stream};

/// What changed about the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The way the data takes now; `None` while there is no connection.
    Path(Option<Path>),
    /// The computer is reached in another way from now on. This replaces the access that was saved.
    Renewed(Box<Access>),
}

/// The way to one computer. Cloning it gives another handle to the same connection.
#[derive(Debug, Clone)]
pub struct OnDemand(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    access: StdMutex<Access>,
    /// Locked while it connects, so that there is never a second connection.
    held: Mutex<Option<Held>>,
    unused: Duration,
    says: mpsc::UnboundedSender<Event>,
}

#[derive(Debug, Clone)]
struct Held {
    line: Arc<Line>,
    /// How many streams are in use.
    used: watch::Sender<usize>,
}

/// A stream that keeps the connection open.
#[derive(Debug)]
pub struct Used {
    stream: Stream,
    _counts: Counts,
}

#[derive(Debug)]
struct Counts(watch::Sender<usize>);

impl Counts {
    fn new(used: &watch::Sender<usize>) -> Self {
        used.send_modify(|used| *used = used.saturating_add(1));
        Self(used.clone())
    }
}

impl Drop for Counts {
    fn drop(&mut self) {
        self.0.send_modify(|used| *used = used.saturating_sub(1));
    }
}

impl OnDemand {
    /// Connects nowhere yet. A connection ends after it was `unused` for that long. There is an event for each change.
    #[must_use]
    pub fn new(access: Access, unused: Duration) -> (Self, mpsc::UnboundedReceiver<Event>) {
        let (says, events) = mpsc::unbounded_channel();
        let inner = Inner {
            access: StdMutex::new(access),
            held: Mutex::new(None),
            unused,
            says,
        };
        (Self(Arc::new(inner)), events)
    }

    /// The access as it is now.
    #[must_use]
    pub fn access(&self) -> Access {
        let access = self.0.access.lock();
        access.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn renew(&self, access: Access) {
        let mut saved = self.0.access.lock().unwrap_or_else(PoisonError::into_inner);
        saved.clone_from(&access);
        drop(saved);
        self.say(Event::Renewed(Box::new(access)));
    }

    fn say(&self, event: Event) {
        // Nobody listens any more when this fails.
        let _gone = self.0.says.send(event);
    }

    /// A new connection of HTTP to the computer. Connects when there is none.
    ///
    /// # Errors
    /// See [`LineError`].
    pub async fn stream(&self) -> Result<Used, LineError> {
        let mut held = self.0.held.lock().await;
        if let Some(held) = held.as_ref()
            && let Ok(stream) = held.line.stream().await
        {
            return Ok(Used {
                stream,
                _counts: Counts::new(&held.used),
            });
        }
        if held.take().is_some() {
            self.say(Event::Path(None));
        }
        let reach = self.access().reach();
        let reach = reach.map_err(|error| LineError::Network(error.to_string()))?;
        let line = Arc::new(Line::open(&reach).await?);
        let stream = line.stream().await?;
        let used = watch::Sender::new(0);
        let counts = Counts::new(&used);
        let new = Held { line, used };
        *held = Some(new.clone());
        drop(held);
        tokio::spawn(self.clone().follow(new));
        Ok(Used {
            stream,
            _counts: counts,
        })
    }

    /// Says what changes about one connection, until it ends or nobody uses it.
    async fn follow(self, held: Held) {
        let mut path = held.line.path();
        let now = path.borrow_and_update().clone();
        self.say(Event::Path(now));
        let access = self.access();
        let renews = async {
            if let Some(renewed) = access.renewed(&held.line).await {
                // The user may have chosen the relay meanwhile.
                let only_relay = self.access().only_relay;
                self.renew(renewed.with_only_relay(only_relay));
            }
            std::future::pending::<()>().await;
        };
        tokio::pin!(renews);
        loop {
            tokio::select! {
                changed = path.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let now = path.borrow_and_update().clone();
                    self.say(Event::Path(now));
                }
                _ = held.line.ended() => break,
                () = unused(&held.used, self.0.unused) => {
                    let current = self.0.held.lock().await;
                    // Somebody may have come just now.
                    if *held.used.borrow() == 0 {
                        self.end(current, &held).await;
                        return;
                    }
                }
                () = &mut renews => {}
            }
        }
        let current = self.0.held.lock().await;
        self.end(current, &held).await;
    }

    async fn end(&self, mut current: tokio::sync::MutexGuard<'_, Option<Held>>, held: &Held) {
        let is_current = current
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(&current.line, &held.line));
        if is_current {
            *current = None;
            self.say(Event::Path(None));
        }
        drop(current);
        held.line.close().await;
    }

    /// For tests: sends everything through the relay, or takes the best way again. The next stream connects anew.
    pub async fn use_only_relay(&self, only_relay: bool) {
        let access = self.access();
        if access.only_relay == only_relay {
            return;
        }
        self.renew(access.with_only_relay(only_relay));
        self.close().await;
    }

    /// Says that this device is in another network now.
    pub async fn network_changed(&self) {
        let held = self.0.held.lock().await.clone();
        if let Some(held) = held {
            held.line.network_changed().await;
        }
    }

    /// Ends the connection when nobody uses it, without waiting for its time to be over. The system may have held this
    /// device or the app, and such a connection only looks as if it were there. Never blocks; the next stream connects
    /// anew. Needs the runtime of Tokio.
    pub fn close_unused(&self) {
        // While somebody holds it, it is about to be used.
        let Ok(mut current) = self.0.held.try_lock() else {
            return;
        };
        let is_unused = |held: &mut Held| *held.used.borrow() == 0;
        if let Some(held) = current.take_if(is_unused) {
            self.say(Event::Path(None));
            tokio::spawn(async move { held.line.close().await });
        }
    }

    /// Ends the connection and all streams of it.
    pub async fn close(&self) {
        let held = self.0.held.lock().await.take();
        if let Some(held) = held {
            self.say(Event::Path(None));
            held.line.close().await;
        }
    }
}

/// Waits until nobody used the connection for a while.
async fn unused(used: &watch::Sender<usize>, long: Duration) {
    let mut used = used.subscribe();
    loop {
        // The sender is there as long as this waits.
        if used.wait_for(|used| *used == 0).await.is_err() {
            return;
        }
        tokio::select! {
            () = sleep(long) => return,
            _ = used.changed() => {}
        }
    }
}

impl AsyncRead for Used {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for Used {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, bytes)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}
