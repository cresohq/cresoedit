//! What a program writes about itself: the daily log file, with a bounded number of kept files, and
//! the report of a crash.

mod writer;

use std::io::{self, IsTerminal as _, Write as _};
use std::panic;
use std::path::Path;

use tracing_appender::rolling::{Builder, InitError, RollingFileAppender, Rotation};
use tracing_subscriber::prelude::*;
use tracing_subscriber::{EnvFilter, Layer, Registry};

pub use self::writer::LogGuard;
use self::writer::LogWriter;
use crate::bug_report::APP_LOG_NAME;
use crate::{LogLevel, ensure_logs_dir, write_crash_report};

/// Something else that hears what is logged.
pub type Listener = Box<dyn Layer<Registry> + Send + Sync>;

fn resolve_env_filter(config_level: LogLevel) -> EnvFilter {
    // Prefer CRESO_LOG, then RUST_LOG, then the persisted settings value.
    if let Ok(raw) = std::env::var("CRESO_LOG")
        && let Ok(filter) = EnvFilter::try_new(&raw)
    {
        return filter;
    }
    if let Ok(filter) = EnvFilter::try_from_default_env() {
        return filter;
    }
    EnvFilter::new(config_level.default_env_filter())
}

/// Logs to the standard error output and the daily file from now on. Call it once.
///
/// Keep what it returns until the program ends; `None` when there is no file.
pub fn start(config_level: LogLevel, listener: Option<Listener>) -> Option<LogGuard> {
    let opened = ensure_logs_dir().and_then(|dir| {
        open_log(&dir).map_err(|err| {
            let reason = format!("could not open log file in {}: {err}", dir.display());
            io::Error::new(err.kind(), reason)
        })
    });
    let (file, guard) = match opened {
        Ok((writer, guard)) => {
            let layer = tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .with_target(true);
            (Some(layer), Some(guard))
        }
        Err(err) => {
            let _ = writeln!(io::stderr(), "cresoedit: no log file: {err}");
            (None, None)
        }
    };
    let shown = tracing_subscriber::fmt::layer()
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .with_target(true);
    tracing_subscriber::registry()
        .with(listener)
        .with(resolve_env_filter(config_level))
        .with(shown)
        .with(file)
        .init();
    guard
}

/// Leaves a report behind when this program panics.
pub fn report_panics() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(|| String::from("<unknown>"), ToString::to_string);
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| String::from("Box<dyn Any>"));
        write_crash_report(&format!("location={location}\n{payload}"));
        previous(info);
    }));
}

/// Number of daily log files kept in the logs directory (including today's).
const MAX_LOG_FILES: usize = 14;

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
fn build_file_appender(dir: &Path) -> Result<RollingFileAppender, InitError> {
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
fn open_log(dir: &Path) -> io::Result<(LogWriter, LogGuard)> {
    writer::write_in_background(build_file_appender(dir).map_err(io::Error::other)?)
}

#[cfg(test)]
mod tests;
