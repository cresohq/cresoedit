//! Daily log file appender with a bounded number of kept files.

pub(crate) mod writer;

use std::io;
use std::path::Path;

use creso_core::bug_report::APP_LOG_NAME;
use tracing_appender::rolling::{Builder, InitError, RollingFileAppender, Rotation};

use self::writer::{LogGuard, LogWriter};

/// Number of daily log files kept in the logs directory (including today's).
pub(crate) const MAX_LOG_FILES: usize = 14;

/// Builds the daily rolling appender for `dir`.
///
/// Unlike `tracing_appender::rolling::daily`, this never panics: when today's
/// log file cannot be created or opened (read-only directory, full disk, …) it
/// returns the error so the caller can fall back to stderr logging. Older
/// `cresoedit.log.*` files beyond [`MAX_LOG_FILES`] are deleted.
///
/// # Errors
///
/// Returns the appender's [`InitError`] when the log file cannot be opened.
pub(crate) fn build_file_appender(dir: &Path) -> Result<RollingFileAppender, InitError> {
    Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix(APP_LOG_NAME)
        .max_log_files(MAX_LOG_FILES)
        .build(dir)
}

/// Opens the daily log in `dir` and starts the thread that writes to it.
///
/// # Errors
///
/// Returns why the log file cannot be opened or the thread cannot be started.
pub(crate) fn open_log(dir: &Path) -> io::Result<(LogWriter, LogGuard)> {
    writer::write_in_background(build_file_appender(dir).map_err(io::Error::other)?)
}

#[cfg(test)]
mod tests;
