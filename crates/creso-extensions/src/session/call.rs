//! A request in flight: waiting for its answer, or cancelling it.

use std::sync::Weak;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use creso_extension_api::session::HostMessage;
use serde_json::Value;

use super::pending::Outcome;
use super::{Prompt, Shared, prompts};
use crate::ExtensionError;

/// How often [`PendingCall::wait_while`] asks whether to keep waiting.
pub const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// A request in flight. Dropping it before the answer cancels the request.
#[derive(Debug)]
pub struct PendingCall {
    pub(super) id: u64,
    pub(super) revision: Option<u64>,
    pub(super) deadline: Instant,
    pub(super) answer: Receiver<Outcome>,
    pub(super) shared: Weak<Shared>,
    pub(super) finished: bool,
}

impl PendingCall {
    /// Request id within the session.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Resource version the request was built from, to recognize stale answers.
    pub const fn revision(&self) -> Option<u64> {
        self.revision
    }

    /// Waits until the answer arrives or the deadline passes.
    ///
    /// # Errors
    /// [`ExtensionError::Timeout`] after the deadline (the extension is told to cancel),
    /// [`ExtensionError::Provider`] for an error answer, [`ExtensionError::Cancelled`] when the
    /// extension cancelled, and the session's end reason when it stopped.
    pub fn wait(mut self) -> Result<Value, ExtensionError> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        match self.answer.recv_timeout(remaining) {
            Ok(outcome) => {
                self.finished = true;
                outcome
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(id) = self.shared.upgrade().and_then(|shared| shared.log.clone()) {
                    crate::logs::record_error(&id, &ExtensionError::Timeout);
                }
                Err(ExtensionError::Timeout)
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.finished = true;
                Err(ExtensionError::Stopped)
            }
        }
    }

    /// Like [`Self::wait`], but checks `keep_waiting` every [`POLL_INTERVAL`] and cancels the
    /// request as soon as it returns `false`.
    ///
    /// # Errors
    /// See [`Self::wait`]; [`ExtensionError::Cancelled`] when `keep_waiting` gave up.
    pub fn wait_while(mut self, keep_waiting: impl Fn() -> bool) -> Result<Value, ExtensionError> {
        loop {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return self.wait();
            }
            match self.answer.recv_timeout(remaining.min(POLL_INTERVAL)) {
                Ok(outcome) => {
                    self.finished = true;
                    return outcome;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.finished = true;
                    return Err(ExtensionError::Stopped);
                }
                // Dropping the call tells the extension to cancel.
                Err(RecvTimeoutError::Timeout) if !keep_waiting() => {
                    return Err(ExtensionError::Cancelled);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Stops waiting and tells the extension to cancel the request.
    pub fn cancel(self) {}
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut state = shared.state();
        if state.pending.abandon(self.id) {
            // A full queue means the extension is not reading; it will answer the request
            // eventually, and that late answer is ignored.
            let _ = state.send(&HostMessage::Cancel { id: self.id });
            // Its progress item goes now; a late answer no longer counts.
            let request = self.id;
            prompts::show(shared.prompts().accept(
                Prompt::Done { request },
                |_| false,
                Instant::now(),
            ));
        }
    }
}
