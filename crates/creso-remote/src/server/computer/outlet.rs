//! What leaves for another computer: at once, or through a relay in steps.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use futures_util::SinkExt as _;
use futures_util::stream::SplitSink;
use tokio::time::Instant;

use crate::server::live_call::SEND_TIMEOUT;

/// A relay counts the messages of a day, and the answer of an agent comes word by word. What leaves within this time
/// goes through it together.
pub(super) const STEP: Duration = Duration::from_millis(300);

/// Tells whether a connection goes through a relay now (Smart Connect).
#[derive(Clone)]
pub(in crate::server) struct Relayed(pub(in crate::server) Arc<dyn Fn() -> bool + Send + Sync>);

impl fmt::Debug for Relayed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Relayed(…)")
    }
}

/// The sending half of a connection. Every function returns `false` when the computer is gone.
pub(super) struct Outlet {
    tx: SplitSink<WebSocket, Message>,
    relayed: Option<Relayed>,
    /// When a part left last.
    left: Option<Instant>,
    /// When what was collected leaves.
    due: Option<Instant>,
}

impl Outlet {
    pub(super) const fn new(tx: SplitSink<WebSocket, Message>, relayed: Option<Relayed>) -> Self {
        Self {
            tx,
            relayed,
            left: None,
            due: None,
        }
    }

    /// When [`Self::flush`] has something to do.
    pub(super) const fn due(&self) -> Option<Instant> {
        self.due
    }

    pub(super) const fn sink(&mut self) -> &mut SplitSink<WebSocket, Message> {
        &mut self.tx
    }

    /// Sends a part of a message, or puts it behind what was collected.
    pub(super) async fn add(&mut self, part: String) -> bool {
        let part = Message::Text(part.into());
        let now = Instant::now();
        let is_relayed = || self.relayed.as_ref().is_some_and(|relayed| (relayed.0)());
        self.due = self.due.or_else(|| next_step(self.left, now, is_relayed));
        if self.due.is_some() {
            return in_time(self.tx.feed(part)).await;
        }
        self.left = Some(now);
        in_time(self.tx.send(part)).await
    }

    /// Sends what was collected.
    pub(super) async fn flush(&mut self) -> bool {
        if self.due.take().is_some() {
            self.left = Some(Instant::now());
        }
        in_time(self.tx.flush()).await
    }

    /// Asks whether the computer is still there. What was collected leaves with it.
    pub(super) async fn ping(&mut self) -> bool {
        let fed = in_time(self.tx.feed(Message::Ping(Vec::new().into()))).await;
        fed && self.flush().await
    }

    /// Sends what was collected and ends the connection.
    pub(super) async fn close(mut self) {
        // The computer notices the end without it as well.
        let _ = tokio::time::timeout(Duration::from_millis(500), self.tx.close()).await;
    }
}

/// When a part leaves that has to wait for others. The first one after a pause never waits.
fn next_step(
    left: Option<Instant>,
    now: Instant,
    is_relayed: impl FnOnce() -> bool,
) -> Option<Instant> {
    let next = left? + STEP;
    (next > now && is_relayed()).then_some(next)
}

/// Waits for `due`, or for ever when nothing was collected.
pub(super) async fn until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}

async fn in_time(sending: impl Future<Output = Result<(), axum::Error>>) -> bool {
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, sending).await,
        Ok(Ok(()))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_follows_soon_through_a_relay_waits() {
        let now = Instant::now();
        let cases = [
            ("the first part", None, true, None),
            ("through a relay", Some(now), true, Some(now + STEP)),
            ("straight", Some(now), false, None),
        ];
        for (what, left, relayed, waits) in cases {
            assert_eq!(next_step(left, now, || relayed), waits, "{what}");
        }
        assert_eq!(next_step(Some(now), now + STEP, || true), None, "later");
    }
}
