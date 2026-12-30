//! Writes log lines on a thread of their own, with a queue that takes memory only while it is used.
//!
//! `tracing_appender::non_blocking` does the same with a queue that reserves room for all of its
//! 128,000 lines at the start (4 MiB). A smaller one would lose lines in a burst, and one that
//! waits for room would stop the UI thread while the disk is busy.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use tracing_subscriber::fmt::MakeWriter;

/// Lines that may wait for the disk. More are dropped, so a stuck disk cannot fill the memory.
pub(super) const MAX_WAITING_LINES: usize = 128_000;

/// How long the end of the app waits for the last lines.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(1);

enum Message {
    Line(Vec<u8>),
    /// Everything before it is written; the answer goes to the sender inside.
    Finish(Sender<()>),
}

/// Queues log lines for the writing thread and never waits for it.
pub(super) struct LogWriter {
    queue: Sender<Message>,
    waiting: Arc<AtomicUsize>,
}

/// Writes the waiting lines when it is dropped. Keep it until the app ends.
#[must_use]
#[derive(Debug)]
pub struct LogGuard {
    queue: Sender<Message>,
}

/// Starts the thread that writes to `target`.
///
/// # Errors
///
/// Returns the error of the operating system when the thread cannot be started.
pub(super) fn write_in_background(
    target: impl Write + Send + 'static,
) -> io::Result<(LogWriter, LogGuard)> {
    let (queue, messages) = channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let written = Arc::clone(&waiting);
    thread::Builder::new()
        .name("log-writer".to_owned())
        .spawn(move || write_lines(target, &messages, &written))?;
    let guard = LogGuard {
        queue: queue.clone(),
    };
    Ok((LogWriter { queue, waiting }, guard))
}

fn write_lines(mut target: impl Write, messages: &Receiver<Message>, waiting: &AtomicUsize) {
    while let Ok(message) = messages.recv() {
        match message {
            Message::Line(line) => {
                waiting.fetch_sub(1, Ordering::Relaxed);
                // The log cannot report its own failure, and the next line may succeed again.
                let _ = target.write_all(&line);
            }
            Message::Finish(done) => {
                let _ = target.flush();
                // The guard may have stopped waiting.
                let _ = done.send(());
                return;
            }
        }
    }
}

impl Write for &LogWriter {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        if self.waiting.fetch_add(1, Ordering::Relaxed) >= MAX_WAITING_LINES
            || self.queue.send(Message::Line(line.to_vec())).is_err()
        {
            self.waiting.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogWriter {
    type Writer = &'a Self;

    fn make_writer(&'a self) -> Self::Writer {
        self
    }
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        let (done, finished) = channel();
        if self.queue.send(Message::Finish(done)).is_ok() {
            // A stuck disk must not keep the app from ending.
            let _ = finished.recv_timeout(FLUSH_TIMEOUT);
        }
    }
}

#[cfg(test)]
mod tests;
