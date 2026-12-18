//! A background writer that saves only the newest queued value and can be flushed.
//!
//! Every write of one file (`config.toml`, `session.toml`, `projects.toml`, `agents.json`) goes
//! through one writer, so saves of that file never overlap: a save that started earlier cannot
//! finish after a newer one. A flush (the final save on quit) queues behind a save that is
//! already running and reports when everything handed to the writer before it is on disk.

use std::future::Future;

/// One request for the writer loop.
enum Message<T> {
    /// Save `T` unless a newer value is already queued.
    Write(T),
    /// Optionally save a final value, then drop the sender once everything before it is saved.
    Flush(Option<T>, async_channel::Sender<()>),
}

/// Sends values to a background loop that saves them one at a time, newest first.
#[derive(Debug)]
pub struct CoalescedWriter<T> {
    tx: async_channel::Sender<Message<T>>,
}

impl<T> Clone for CoalescedWriter<T> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
        }
    }
}

/// The writer has stopped; the value was not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriterStopped;

impl<T: Send + 'static> CoalescedWriter<T> {
    /// Creates a writer and the loop that runs `save`. Spawn the loop on a background executor:
    /// `save` blocks on file I/O.
    pub fn new<F>(save: F) -> (Self, impl Future<Output = ()> + Send + 'static)
    where
        F: Fn(T) + Send + 'static,
    {
        let (tx, rx) = async_channel::unbounded::<Message<T>>();
        (Self { tx }, run(rx, save))
    }
}

impl<T> CoalescedWriter<T> {
    /// Queues `value` for saving without waiting.
    ///
    /// # Errors
    /// [`WriterStopped`] when the loop no longer runs.
    pub fn send(&self, value: T) -> Result<(), WriterStopped> {
        self.tx
            .try_send(Message::Write(value))
            .map_err(|_| WriterStopped)
    }

    /// Queues an optional final `value` behind every earlier write. The returned receiver closes
    /// once that value and everything queued before it is saved (or right away when the loop
    /// stopped): await `recv()` on it, which returns an error at that point.
    pub fn flush(&self, value: Option<T>) -> async_channel::Receiver<()> {
        let (done_tx, done_rx) = async_channel::bounded(1);
        // When the loop stopped, the message and `done_tx` are dropped: the receiver closes.
        let _ = self.tx.try_send(Message::Flush(value, done_tx));
        done_rx
    }
}

async fn run<T, F>(rx: async_channel::Receiver<Message<T>>, save: F)
where
    F: Fn(T),
{
    while let Ok(first) = rx.recv().await {
        let mut latest = None;
        let mut waiting = Vec::new();
        let mut take = |message: Message<T>| match message {
            Message::Write(value) => latest = Some(value),
            Message::Flush(value, done) => {
                if value.is_some() {
                    latest = value;
                }
                waiting.push(done);
            }
        };
        take(first);
        while let Ok(next) = rx.try_recv() {
            take(next);
        }
        if let Some(value) = latest {
            save(value);
        }
        // Dropping the senders closes the flush receivers.
        drop(waiting);
    }
}

#[cfg(test)]
mod tests;
