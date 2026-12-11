//! Daily log file appender with a bounded number of kept files.

use std::path::Path;

use creso_core::bug_report::APP_LOG_NAME;
use tracing_appender::rolling::{Builder, InitError, RollingFileAppender, Rotation};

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

#[cfg(test)]
mod tests;
