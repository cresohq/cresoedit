//! Limits on what one extension may send, so a misbehaving process cannot slow down the app.
//!
//! Every check is a counter that is touched once per message and does nothing while the process
//! is quiet. A short burst above a rate is dropped; the extension keeps running. A flood that
//! lasts [`FLOOD_LIMIT`] stops the session, like a reply above the protocol maximum
//! ([`creso_extension_api::session::MAX_LINE`]) or a full outgoing queue. Soft violations are
//! written to the extension's log at most once per [`LOG_INTERVAL`] and kind, never per message.

use std::time::{Duration, Instant};

use creso_extension_api::extension::EVENT_CAPABILITY;
use creso_extension_api::session::{MAX_LINE, MAX_NOTIFY, MAX_NOTIFY_RATE};

/// Most refresh requests per second and extension, over all of its views. Each view is limited
/// further to one render per 500 ms by [`crate::views::RefreshGate`].
pub const MAX_REFRESHES_PER_SECOND: u32 = 20;
/// Most dialogs and progress updates per second and extension.
pub const MAX_EFFECTS_PER_SECOND: u32 = 50;
/// Largest reply (the encoded line) that is delivered. A larger one fails its request with an
/// error; above [`creso_extension_api::session::MAX_LINE`] the session stops.
pub const MAX_REPLY: usize = 2 * 1024 * 1024;

/// Largest answer to `method` in bytes. A command may return a whole document, which JSON makes
/// longer, so it gets the full line.
pub(super) fn reply_limit(method: &str) -> usize {
    if method == EVENT_CAPABILITY {
        MAX_LINE
    } else {
        MAX_REPLY
    }
}
/// Time above a rate after which the session stops instead of dropping messages.
pub const FLOOD_LIMIT: Duration = Duration::from_secs(10);
/// Shortest time between two log entries of the same kind.
pub const LOG_INTERVAL: Duration = Duration::from_secs(60);

/// Session end reason for a refresh flood.
pub(super) const REFRESH_FLOOD: &str = "refresh flood";
/// Session end reason for a flood of dialogs and progress updates.
pub(super) const EFFECT_FLOOD: &str = "effect flood";
/// Session end reason for a flood of notifications.
pub(super) const NOTIFY_FLOOD: &str = "notification flood";
/// Session end reason for a reply above the protocol maximum.
pub(super) const REPLY_TOO_LARGE: &str = "message too large";
/// Session end reason for a full outgoing queue.
pub(super) const QUEUE_OVERFLOW: &str = "queue overflow";

/// What the user reads when a limit stopped the session for `reason`.
pub(super) fn notice(reason: &str) -> Option<&'static str> {
    match reason {
        REFRESH_FLOOD => Some("it kept requesting refreshes faster than allowed"),
        EFFECT_FLOOD => Some("it kept showing dialogs or progress faster than allowed"),
        NOTIFY_FLOOD => Some("it kept reporting results faster than allowed"),
        REPLY_TOO_LARGE => Some("it sent a reply above the size limit"),
        QUEUE_OVERFLOW => Some("it stopped reading messages from the editor"),
        _ => None,
    }
}

const WINDOW: Duration = Duration::from_secs(1);

/// What to do with a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Allow,
    Drop,
    Stop,
}

/// Counts messages per one-second window.
#[derive(Debug)]
struct Rate {
    limit: u32,
    window: Option<Instant>,
    count: u32,
    exceeded: bool,
    /// Start of the unbroken run of windows above the limit.
    flooding: Option<Instant>,
}

impl Rate {
    const fn new(limit: u32) -> Self {
        Self {
            limit,
            window: None,
            count: 0,
            exceeded: false,
            flooding: None,
        }
    }

    fn admit(&mut self, now: Instant) -> Verdict {
        let window = match self.window {
            Some(start) if now.saturating_duration_since(start) < WINDOW => start,
            Some(start) => {
                // A quiet window ends the flood, also when no message came at all.
                if !self.exceeded || now.saturating_duration_since(start) >= WINDOW * 2 {
                    self.flooding = None;
                }
                self.window = Some(now);
                self.count = 0;
                self.exceeded = false;
                now
            }
            None => {
                self.window = Some(now);
                now
            }
        };
        self.count = self.count.saturating_add(1);
        if self.count <= self.limit {
            return Verdict::Allow;
        }
        self.exceeded = true;
        let since = *self.flooding.get_or_insert(window);
        if now.saturating_duration_since(since) >= FLOOD_LIMIT {
            Verdict::Stop
        } else {
            Verdict::Drop
        }
    }
}

/// Counts dropped messages of one kind and tells when to log them.
#[derive(Debug, Default)]
struct Throttle {
    last: Option<Instant>,
    dropped: u64,
}

impl Throttle {
    /// Counts one dropped message. Returns how many were dropped since the last entry when one
    /// is due.
    fn dropped(&mut self, now: Instant) -> Option<u64> {
        self.dropped = self.dropped.saturating_add(1);
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < LOG_INTERVAL)
        {
            return None;
        }
        self.last = Some(now);
        Some(std::mem::take(&mut self.dropped))
    }
}

/// The limits of one session. Lives on its reader thread.
#[derive(Debug)]
pub(super) struct Limits {
    refresh: Rate,
    refresh_log: Throttle,
    effects: Rate,
    effects_log: Throttle,
    notifications: Rate,
    notifications_log: Throttle,
    replies_log: Throttle,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            refresh: Rate::new(MAX_REFRESHES_PER_SECOND),
            refresh_log: Throttle::default(),
            effects: Rate::new(MAX_EFFECTS_PER_SECOND),
            effects_log: Throttle::default(),
            notifications: Rate::new(MAX_NOTIFY_RATE),
            notifications_log: Throttle::default(),
            replies_log: Throttle::default(),
        }
    }
}

impl Limits {
    /// Decides about a refresh request. A dropped one may return a log text.
    pub(super) fn refresh(&mut self, now: Instant) -> (Verdict, Option<String>) {
        let verdict = self.refresh.admit(now);
        let text = (verdict == Verdict::Drop)
            .then(|| self.refresh_log.dropped(now))
            .flatten()
            .map(|count| {
                format!(
                    "Dropped {count} refresh request(s): more than {MAX_REFRESHES_PER_SECOND} per second"
                )
            });
        (verdict, text)
    }

    /// Decides about a dialog or progress update.
    pub(super) fn effect(&mut self, now: Instant) -> (Verdict, Option<String>) {
        let verdict = self.effects.admit(now);
        let text = (verdict == Verdict::Drop)
            .then(|| self.effects_log.dropped(now))
            .flatten()
            .map(|count| {
                format!(
                    "Dropped {count} dialog(s) or progress update(s): more than {MAX_EFFECTS_PER_SECOND} per second"
                )
            });
        (verdict, text)
    }

    /// Decides about a notification of `size` bytes on the wire.
    pub(super) fn notification(&mut self, size: usize, now: Instant) -> (Verdict, Option<String>) {
        let verdict = match self.notifications.admit(now) {
            Verdict::Allow if size > MAX_NOTIFY => Verdict::Drop,
            verdict => verdict,
        };
        let text = (verdict == Verdict::Drop)
            .then(|| self.notifications_log.dropped(now))
            .flatten()
            .map(|count| {
                format!(
                    "Dropped {count} notification(s): more than {MAX_NOTIFY_RATE} per second or above {} KiB",
                    MAX_NOTIFY / 1024
                )
            });
        (verdict, text)
    }

    /// Log text for a reply above its limit, once per [`LOG_INTERVAL`].
    pub(super) fn oversized_reply(&mut self, now: Instant) -> Option<String> {
        self.replies_log
            .dropped(now)
            .map(|count| format!("Refused {count} reply(ies) above the size limit"))
    }
}

#[cfg(test)]
mod tests;
