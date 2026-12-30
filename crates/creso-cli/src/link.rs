//! The connection to the chat manager, which runs the agents. It is found, or started from this
//! program, on a thread of its own, so nothing waits for it.

use std::collections::VecDeque;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use creso_chats_client::connection::{self, Connection, LineEnd, LineEvent};
use creso_chats_client::protocol::{Env, ToLogic};
use creso_manager::{Connector, Greeting, Launch, Place};

/// A manager that ends this often within [`CRASH_SPAN`] is not started again by itself.
const MOST_CRASHES: usize = 3;
const CRASH_SPAN: Duration = Duration::from_secs(60);

/// The sending half of a connection.
pub(crate) trait Speaks: Send {
    fn say(&self, message: ToLogic);
    /// Does not wait for an older manager any longer: what works there is stopped.
    fn change_now(&self);
}

impl Speaks for Connection {
    fn say(&self, message: ToLogic) {
        Self::say(self, message);
    }

    fn change_now(&self) {
        Self::change_now(self);
    }
}

/// Something that happens on a connection.
pub(crate) enum LinkEvent {
    /// Messages can be said. They wait until there is a manager.
    Line(Box<dyn Speaks>, Env),
    Event(LineEvent),
    /// Everything was sent, and the connection has ended.
    Closed,
}

/// A [`LinkEvent`] of the connection with this number.
pub(crate) struct LinkMessage {
    pub(crate) attempt: u64,
    pub(crate) event: LinkEvent,
}

/// Connects to the manager of this user, and starts one when there is none. Returns at once.
/// `deliver` returns whether anybody still listens.
pub(crate) fn connect(
    attempt: u64,
    deliver: impl Fn(LinkMessage) -> bool + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new()
        .name(String::from("creso-cli-link"))
        .spawn(move || {
            let deliver = |event| deliver(LinkMessage { attempt, event });
            let found = Launch::own().and_then(|launch| {
                let connector = Connector::new(Place::of_user(), Greeting::own(&[]), launch);
                connection::connect(connector)
            });
            let events = match found {
                Ok((line, events)) => {
                    if !deliver(LinkEvent::Line(Box::new(line), Env::own())) {
                        return;
                    }
                    events
                }
                Err(err) => {
                    let end = LineEnd::Failed(err.to_string());
                    deliver(LinkEvent::Event(LineEvent::Ended(end)));
                    return;
                }
            };
            while let Ok(event) = events.recv_blocking() {
                if !deliver(LinkEvent::Event(event)) {
                    return;
                }
            }
            deliver(LinkEvent::Closed);
        })
        .map(drop)
}

/// When the manager was lost lately.
#[derive(Debug, Default)]
pub(crate) struct Crashes(VecDeque<Instant>);

impl Crashes {
    /// Notes one at `now`. Returns whether there were too many.
    pub(crate) fn note(&mut self, now: Instant) -> bool {
        let is_recent = |at: &Instant| now.duration_since(*at) < CRASH_SPAN;
        self.0.retain(is_recent);
        self.0.push_back(now);
        self.0.len() >= MOST_CRASHES
    }

    pub(crate) fn forget(&mut self) {
        self.0.clear();
    }
}

/// Why there is no connection, and what to do. `None` when it is worth to connect again.
pub(crate) fn why_down(end: &LineEnd) -> Option<String> {
    Some(match end {
        LineEnd::Lost | LineEnd::HandedOver => return None,
        LineEnd::UpdateThisProgram(version) => format!(
            "The chats are used by CresoEdit {version}, which is newer than this cresocli \
             ({own}). Update it with `cresocli update`, then start it again.",
            own = creso_core::APP_VERSION
        ),
        LineEnd::NotUnderstood => String::from(
            "This cresocli and the running chat manager do not understand each other. Update \
             CresoEdit and cresocli to the same version.",
        ),
        LineEnd::DidNotStart(status) => {
            format!("The chat manager did not start ({status}). Its log tells more.")
        }
        LineEnd::NotAnswering => String::from(
            "The chat manager does not answer. End the process `--chat-manager`, then try again.",
        ),
        LineEnd::Failed(reason) => format!("No connection to the chat manager: {reason}"),
    })
}

/// What is said when the manager ended too often.
pub(crate) const CRASHES: &str =
    "The chat manager ended several times in a row. The next message tries again.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_crashes_in_a_row_stop_the_manager_from_starting_again() {
        let start = Instant::now();
        let mut crashes = Crashes::default();
        for minutes in 0..10 {
            assert!(!crashes.note(start + CRASH_SPAN * minutes));
        }
        let later = start + CRASH_SPAN * 20;
        assert!(!crashes.note(later) && !crashes.note(later));
        assert!(crashes.note(later));
        crashes.forget();
        assert!(!crashes.note(later));
    }
}
