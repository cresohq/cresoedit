//! Recent output and failures of each extension, kept in memory for **Show Log**.
//!
//! A log exists only for extensions whose processes ran in this app session. Each one keeps at
//! most [`MAX_STDERR_LINES`] stderr lines and [`MAX_EVENTS`] errors, crashes, and timeouts, and
//! every line is cut at [`MAX_LINE`] bytes. Nothing is written to disk or sent anywhere.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, BufReader};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use crate::ExtensionError;

/// stderr lines kept per extension.
pub const MAX_STDERR_LINES: usize = 500;
/// Errors, crashes, and timeouts kept per extension.
pub const MAX_EVENTS: usize = 100;
/// Longest kept line in UTF-8 bytes; longer lines end with `…`.
pub const MAX_LINE: usize = 1000;
/// Longest stderr line read in one piece; the rest of a longer line is dropped.
const MAX_READ_LINE: usize = 64 * 1024;

/// Logs by extension id.
static LOGS: Mutex<BTreeMap<String, Buffer>> = Mutex::new(BTreeMap::new());

/// What a log entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    /// A line the extension wrote to stderr.
    Stderr,
    /// A failed request: invalid output, a refused start, or an error the extension reported.
    Error,
    /// The process exited unexpectedly or broke the protocol.
    Crash,
    /// The extension did not answer in time.
    Timeout,
}

impl LogKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Stderr => "stderr",
            Self::Error => "error",
            Self::Crash => "crash",
            Self::Timeout => "timeout",
        }
    }
}

/// One line of an extension log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// When it was recorded.
    pub at: SystemTime,
    /// What it records.
    pub kind: LogKind,
    /// The line, without a terminator.
    pub text: String,
}

#[derive(Debug, Default)]
struct Buffer {
    /// Entries with the sequence number they were recorded with.
    stderr: VecDeque<(u64, LogEntry)>,
    events: VecDeque<(u64, LogEntry)>,
    next: u64,
}

impl Buffer {
    fn push(&mut self, kind: LogKind, text: &str) {
        let (queue, max) = if kind == LogKind::Stderr {
            (&mut self.stderr, MAX_STDERR_LINES)
        } else {
            (&mut self.events, MAX_EVENTS)
        };
        if queue.len() >= max {
            queue.pop_front();
        }
        let entry = LogEntry {
            at: SystemTime::now(),
            kind,
            text: shorten(text),
        };
        queue.push_back((self.next, entry));
        self.next = self.next.wrapping_add(1);
    }

    fn entries(&self) -> Vec<LogEntry> {
        let mut all: Vec<&(u64, LogEntry)> = self.stderr.iter().chain(&self.events).collect();
        all.sort_by_key(|(sequence, _)| *sequence);
        all.into_iter().map(|(_, entry)| entry.clone()).collect()
    }
}

fn logs() -> MutexGuard<'static, BTreeMap<String, Buffer>> {
    LOGS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Cuts `text` at [`MAX_LINE`] bytes on a character boundary and drops control characters.
fn shorten(text: &str) -> String {
    let text = text.trim_end_matches(['\r', '\n']);
    let mut out = String::with_capacity(text.len().min(MAX_LINE + 3));
    for character in text.chars() {
        if out.len() + character.len_utf8() > MAX_LINE {
            out.push('…');
            break;
        }
        out.push(if character.is_control() && character != '\t' {
            ' '
        } else {
            character
        });
    }
    out
}

/// Adds one entry to the log of extension `id`.
pub(crate) fn record(id: &str, kind: LogKind, text: &str) {
    let mut logs = logs();
    if let Some(buffer) = logs.get_mut(id) {
        buffer.push(kind, text);
    } else {
        let mut buffer = Buffer::default();
        buffer.push(kind, text);
        logs.insert(id.to_owned(), buffer);
    }
}

/// Records a failed request of extension `id`, classified by `error`.
pub(crate) fn record_error(id: &str, error: &ExtensionError) {
    let kind = match error {
        ExtensionError::Timeout => LogKind::Timeout,
        ExtensionError::Exit(_) | ExtensionError::Stopped => LogKind::Crash,
        // Not a failure of the extension.
        ExtensionError::Cancelled | ExtensionError::Busy | ExtensionError::Credentials(_) => {
            return;
        }
        _ => LogKind::Error,
    };
    record(id, kind, &error.to_string());
}

/// Records every stderr line of extension `id` until end of input. Run on its own thread.
pub(crate) fn drain_stderr(id: &str, stderr: impl io::Read) {
    let mut reader = BufReader::new(stderr);
    loop {
        match crate::paged_api::lines::read_line(&mut reader, MAX_READ_LINE) {
            Ok(Some(crate::paged_api::lines::Line::Complete(line))) => {
                record(id, LogKind::Stderr, &String::from_utf8_lossy(&line));
            }
            Ok(Some(crate::paged_api::lines::Line::TooLong)) => {
                record(
                    id,
                    LogKind::Stderr,
                    "(a line longer than 64 KiB was left out)",
                );
                // Skip the rest of the long line.
                if skip_line(&mut reader).is_err() {
                    return;
                }
            }
            Ok(None) | Err(_) => return,
        }
    }
}

fn skip_line(reader: &mut impl io::BufRead) -> io::Result<()> {
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(());
        }
        if let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
            reader.consume(end + 1);
            return Ok(());
        }
        let length = buffer.len();
        reader.consume(length);
    }
}

/// The log of extension `id`, oldest first. Empty when its processes have not run.
pub fn entries(id: &str) -> Vec<LogEntry> {
    logs().get(id).map_or_default(Buffer::entries)
}

/// Forgets the log of extension `id`.
pub fn clear(id: &str) {
    logs().remove(id);
}

/// The log as text, one entry per line with a local time stamp.
pub fn format(entries: &[LogEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let stamp = jiff::Timestamp::try_from(entry.at).map_or_else(
            |_| "????-??-?? ??:??:??".to_owned(),
            |stamp| {
                stamp
                    .to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%Y-%m-%d %H:%M:%S%.3f")
                    .to_string()
            },
        );
        out.push_str(&stamp);
        out.push(' ');
        out.push_str(entry.kind.label());
        out.push_str(": ");
        out.push_str(&entry.text);
        out.push('\n');
    }
    out
}
