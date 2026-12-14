//! Non-blocking dispatch of terminal query replies from the PTY reader thread.
//!
//! Writing replies directly on the PTY reader thread would deadlock if a program in raw mode
//! floods terminal queries without reading its stdin: once the kernel PTY input buffer fills,
//! the reader would block in `write_all`, stop draining stdout, and stall the program and the
//! shared PTY writer mutex.
//!
//! Instead, [`ReplyDispatcher`] lazily spawns a dedicated writer thread on the first reply and
//! feeds it through a bounded channel with `try_send`, dropping excess replies when the queue
//! is full so the reader thread never blocks.

use std::io::Write;
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Mutex, Weak};
use std::thread;

use tracing::{debug, warn};

use super::lock_unpoisoned;

/// Maximum number of queued reply chunks before excess replies are dropped.
const REPLY_QUEUE_CAPACITY: usize = 64;

/// Weak reference to the session's PTY master writer.
///
/// Holding a `Weak` ensures [`super::TerminalSession`] still controls when `UnixMasterWriter`
/// drops (which sends `\n` + `VEOF` on Unix) instead of keeping it alive until background
/// threads finish.
pub(super) type WeakWriter = Weak<Mutex<Box<dyn Write + Send>>>;

/// Lazily spawned, bounded dispatcher for sending terminal query replies back to the PTY.
///
/// Costs zero threads and zero channels until a program actually emits a terminal query.
pub(super) struct ReplyDispatcher {
    writer: WeakWriter,
    sender: Option<SyncSender<Vec<u8>>>,
    capacity: usize,
    disabled: bool,
}

impl ReplyDispatcher {
    /// Creates a new idle dispatcher that will spawn its writer thread on the first reply.
    pub(super) fn new(writer: WeakWriter) -> Self {
        Self::with_capacity(writer, REPLY_QUEUE_CAPACITY)
    }

    fn with_capacity(writer: WeakWriter, capacity: usize) -> Self {
        Self {
            writer,
            sender: None,
            capacity,
            disabled: false,
        }
    }

    /// Queues `replies` for writing without blocking the caller.
    ///
    /// Returns `true` if the bytes were accepted by the queue, or `false` if they were dropped
    /// (empty, queue full, writer thread could not start, or the PTY writer closed).
    pub(super) fn send(&mut self, replies: Vec<u8>) -> bool {
        if replies.is_empty() || self.disabled {
            return false;
        }
        let Some(sender) = self.ensure_sender() else {
            return false;
        };
        match sender.try_send(replies) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                debug!("dropping terminal query reply because the reply queue is full");
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.sender = None;
                self.disabled = true;
                false
            }
        }
    }

    fn ensure_sender(&mut self) -> Option<&SyncSender<Vec<u8>>> {
        if self.sender.is_none() {
            if self.writer.strong_count() == 0 {
                self.disabled = true;
                return None;
            }
            let (tx, rx) = mpsc::sync_channel(self.capacity);
            let writer = Weak::clone(&self.writer);
            match thread::Builder::new()
                .name("creso-pty-replies".to_owned())
                .spawn(move || run_reply_writer(&rx, &writer))
            {
                Ok(_) => self.sender = Some(tx),
                Err(err) => {
                    warn!(error = %err, "could not spawn PTY reply writer thread");
                    self.disabled = true;
                    return None;
                }
            }
        }
        self.sender.as_ref()
    }
}

/// Drains queued terminal query replies and writes them to the PTY master writer.
fn run_reply_writer(rx: &mpsc::Receiver<Vec<u8>>, writer: &WeakWriter) {
    while let Ok(replies) = rx.recv() {
        let Some(writer) = writer.upgrade() else {
            break;
        };
        let mut guard = lock_unpoisoned(&writer);
        let written = guard.write_all(&replies).and_then(|()| guard.flush());
        if let Err(err) = written {
            debug!(error = %err, "could not send terminal query reply to the PTY");
            break;
        }
    }
}

#[cfg(test)]
mod tests;
