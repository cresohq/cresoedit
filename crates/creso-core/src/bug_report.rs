//! Collects a bounded summary of application logs for a user-reviewed bug report.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::{APP_NAME, APP_VERSION, crash_last_path, logs_dir};

/// File name prefix shared by the rolling app logger and the report reader.
pub const APP_LOG_NAME: &str = "cresoedit.log";
const APP_LOG_BYTES: u64 = 128 * 1024;
const CRASH_LOG_BYTES: u64 = 1024;
const MAX_EVENTS: usize = 30;

/// Initial Markdown draft, with the environment of the running application.
pub fn draft() -> String {
    format!(
        "## Summary\n\n\n## Steps to reproduce\n\n1. \n\n## Expected behavior\n\n\n\
         ## Actual behavior\n\n\n## Environment\n\n- {APP_NAME} {APP_VERSION}\n- {} ({})\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// Reads the local diagnostic summary. Call this from a background worker.
#[must_use]
pub fn diagnostics(include_crash: bool) -> Option<String> {
    let crash_path = include_crash.then(crash_last_path);
    diagnostics_in(&logs_dir(), crash_path.as_deref())
}

fn diagnostics_in(log_dir: &Path, crash_path: Option<&Path>) -> Option<String> {
    let mut files: Vec<_> = fs::read_dir(log_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_file())
                && entry.file_name().to_str().is_some_and(is_daily_log)
        })
        .collect();
    files.sort_unstable_by_key(fs::DirEntry::file_name);

    let mut events = VecDeque::new();
    for file in files.iter().rev().take(2).rev() {
        let Ok(log) = read_log(&file.path(), APP_LOG_BYTES, true) else {
            continue;
        };
        for event in log.lines().filter_map(app_event) {
            if events.len() == MAX_EVENTS {
                events.pop_front();
            }
            events.push_back(event);
        }
    }

    let crash = crash_path
        .and_then(|path| read_log(path, CRASH_LOG_BYTES, false).ok())
        .and_then(|log| crash_summary(&log));
    if events.is_empty() && crash.is_none() {
        return None;
    }

    let mut summary = String::from("## Diagnostics\n");
    if let Some(crash) = crash {
        let _ = write!(summary, "\n{crash}\n");
    }
    if !events.is_empty() {
        summary.push_str("\nRecent application events\n\n```text\n");
        for event in events {
            let _ = writeln!(summary, "{event}");
        }
        summary.push_str("```\n");
    }
    Some(summary)
}

fn is_daily_log(name: &str) -> bool {
    name.strip_prefix(APP_LOG_NAME)
        .and_then(|suffix| suffix.strip_prefix('.'))
        .is_some_and(is_date)
}

fn read_log(path: &Path, limit: u64, tail: bool) -> io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = if tail { len.saturating_sub(limit) } else { 0 };
    // Include one preceding byte so a complete line at the boundary is retained.
    file.seek(SeekFrom::Start(start.saturating_sub(1)))?;
    let mut bytes = Vec::new();
    file.take(limit + u64::from(start > 0))
        .read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    if start == 0 {
        Ok(text.into_owned())
    } else {
        Ok(text
            .split_once('\n')
            .map_or("", |(_, rest)| rest)
            .to_owned())
    }
}

fn app_event(line: &str) -> Option<String> {
    let (timestamp, rest) = line.split_once(' ')?;
    if !is_timestamp(timestamp) {
        return None;
    }
    let (level, rest) = rest.trim_start().split_once(' ')?;
    let (target, fields) = rest.split_once(": ")?;
    let (crate_name, _) = target.split_once("::").unwrap_or((target, ""));
    let area = match crate_name {
        "creso_ui" => "UI",
        "creso_app" | "creso_core" => "App",
        "creso_agents" => "Agents",
        "creso_git" => "Git",
        "creso_projects" => "Projects",
        "creso_terminal" => "Terminal",
        "creso_speech" => "Speech",
        "creso_extensions" => "Extensions",
        "creso_remote" => "Remote",
        _ => return None,
    };

    // These messages are fixed strings. The trailing fields can contain paths,
    // subprocess output or raw agent frames, so only emit the known text.
    let message = [
        "Launching CresoEdit UI",
        "Restoring CresoEdit windows from previous session",
        "Failed to restore saved editor window",
        "Failed to list project folder",
        "Failed to start filesystem watcher",
        "Failed to load file",
        "Atomic save failed",
        "Automatic git fetch failed",
        "Unrecognized JSON-RPC frame",
        "PTY reader stopped on I/O error",
    ]
    .into_iter()
    .find(|message| {
        fields
            .strip_prefix(message)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    });
    match (level, message) {
        ("ERROR" | "WARN" | "INFO", Some(message)) => {
            Some(format!("{timestamp} {level} {area} — {message}"))
        }
        ("ERROR" | "WARN", None) => Some(format!("{timestamp} {level} {area}")),
        _ => None,
    }
}

fn is_date(date: &str) -> bool {
    let mut parts = date.split('-');
    [4, 2, 2].into_iter().all(|len| {
        parts
            .next()
            .is_some_and(|part| part.len() == len && part.bytes().all(|byte| byte.is_ascii_digit()))
    }) && parts.next().is_none()
}

fn is_timestamp(timestamp: &str) -> bool {
    let Some((date, clock)) = timestamp.split_once('T') else {
        return false;
    };
    let Some(clock) = clock.strip_suffix('Z') else {
        return false;
    };
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, "0"));
    let mut parts = clock.split(':');
    is_date(date)
        && (1..=9).contains(&fraction.len())
        && fraction.bytes().all(|byte| byte.is_ascii_digit())
        && (0..3).all(|_| {
            parts.next().is_some_and(|part| {
                part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
        && parts.next().is_none()
}

fn crash_summary(log: &str) -> Option<String> {
    let mut lines = log.lines();
    let timestamp = lines
        .next()?
        .strip_prefix("=== CresoEdit crash @ unix=")?
        .strip_suffix(" ===")?
        .parse::<u64>()
        .ok()?;
    let mut summary = format!("CresoEdit panic (Unix time {timestamp})");
    if let Some(location) = lines.next().and_then(source_location) {
        let _ = write!(summary, ", source `{location}`");
    }
    Some(summary)
}

fn source_location(line: &str) -> Option<&str> {
    // Rust panic locations in our own code use repository-relative paths.
    let location = line.strip_prefix("location=crates/")?;
    let (file_and_line, column) = location.rsplit_once(':')?;
    let (file, line) = file_and_line.rsplit_once(':')?;
    line.parse::<u32>().ok()?;
    column.parse::<u32>().ok()?;
    let (crate_name, source) = file.strip_suffix(".rs")?.split_once("/src/")?;
    if !crate_name.starts_with("creso-") {
        return None;
    }
    let valid_segment = |segment: &str| {
        !segment.is_empty()
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    (valid_segment(crate_name) && source.split('/').all(valid_segment)).then_some(location)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_known_events_without_log_fields() {
        let event = "2026-12-02T10:20:30.123Z  WARN creso_agents::protocol::jsonrpc: Unrecognized JSON-RPC frame payload=secret-token";
        assert_eq!(
            app_event(event).as_deref(),
            Some("2026-12-02T10:20:30.123Z WARN Agents — Unrecognized JSON-RPC frame")
        );
        assert_eq!(
            app_event("2026-12-02T10:20:30Z ERROR creso_ui::unknown: /Users/private/project")
                .as_deref(),
            Some("2026-12-02T10:20:30Z ERROR UI")
        );
        assert_eq!(
            app_event("secret-token ERROR creso_ui: Atomic save failed"),
            None
        );
        assert_eq!(
            app_event("2026-12-02T10:20:30Z DEBUG creso_ui: Atomic save failed"),
            None
        );
    }

    #[test]
    fn bounds_summary_and_includes_crash_only_on_request() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let older = "2026-12-01T10:20:30Z WARN creso_git: Previous day\n";
        let newer = "2026-12-02T10:20:30Z WARN creso_ui: New day\n";
        fs::write(tmp.path().join("cresoedit.log.2026-12-01"), older)?;
        fs::write(
            tmp.path().join("cresoedit.log.2026-12-02"),
            newer.repeat(MAX_EVENTS - 1),
        )?;
        fs::write(tmp.path().join("cresoedit.log.backup"), newer)?;
        let crash = tmp.path().join("last-crash.log");
        fs::write(
            &crash,
            "=== CresoEdit crash @ unix=123 ===\nlocation=crates/creso-app/src/main.rs:22:13\nsecret payload",
        )?;

        let log_summary = diagnostics_in(tmp.path(), None).unwrap_or_default();
        assert!(log_summary.contains("2026-12-01T10:20:30Z WARN Git"));
        assert_eq!(log_summary.matches(" WARN ").count(), MAX_EVENTS);
        assert!(!log_summary.contains("panic"));

        fs::write(
            tmp.path().join("cresoedit.log.2026-12-02"),
            newer.repeat(MAX_EVENTS + 1),
        )?;
        let crash_report = diagnostics_in(tmp.path(), Some(&crash)).unwrap_or_default();
        assert!(
            crash_report
                .contains("CresoEdit panic (Unix time 123), source `creso-app/src/main.rs:22:13`")
        );
        assert!(!crash_report.contains("secret payload"));
        assert!(!crash_report.contains(" WARN Git"));
        assert_eq!(crash_report.matches(" WARN ").count(), MAX_EVENTS);
        Ok(())
    }

    #[test]
    fn crash_summary_omits_absolute_or_unrecognized_paths() {
        let header = "=== CresoEdit crash @ unix=123 ===";
        for location in [
            "/Users/name/.cargo/registry/src/dependency/lib.rs:22:13",
            "crates/creso-app/src/../../private.rs:22:13",
        ] {
            let log = format!("{header}\nlocation={location}\nprivate panic message");
            assert_eq!(
                crash_summary(&log).as_deref(),
                Some("CresoEdit panic (Unix time 123)")
            );
        }
    }

    #[test]
    fn log_tail_discards_partial_lines() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("log");
        fs::write(&file, "first line\nlog line\n")?;
        assert_eq!(read_log(&file, 9, true)?, "log line\n");
        assert_eq!(read_log(&file, 11, true)?, "log line\n");
        assert_eq!(read_log(&file, 7, true)?, "");
        assert_eq!(read_log(&file, 5, false)?, "first");
        Ok(())
    }
}
