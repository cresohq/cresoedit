//! Turns the raw output of `gh run view --log` into readable, capped text.
//!
//! `gh` prints `JOB<TAB>STEP<TAB>TIMESTAMP MESSAGE` per line, with the runner's color codes
//! and `##[group]` markers. The cleaned log shows a header per step, drops timestamps and
//! markers, and keeps only the last [`LOG_LINE_LIMIT`] lines.

/// Lines a log keeps; older lines are dropped.
pub const LOG_LINE_LIMIT: usize = 2_000;

/// A cleaned job log.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunLog {
    /// Lines joined with `\n`.
    pub text: String,
    /// Number of lines in `text`.
    pub lines: usize,
    /// `true` when the beginning of the log was dropped.
    pub truncated: bool,
}

impl RunLog {
    /// Cleans `raw`; `truncated` says that `gh` output was already cut.
    pub fn from_gh(raw: &str, truncated: bool) -> Self {
        let mut out: Vec<String> = Vec::new();
        let mut step: Option<String> = None;
        for line in raw.lines() {
            let clean = strip_ansi(line);
            let (line_step, message) = split_prefix(&clean);
            if let Some(name) = line_step
                && step.as_deref() != Some(name)
            {
                out.push(format!("── {name}"));
                step = Some(name.to_owned());
            }
            if let Some(message) = clean_message(strip_timestamp(message)) {
                out.push(message);
            }
        }
        let dropped = out.len().saturating_sub(LOG_LINE_LIMIT);
        out.drain(..dropped);
        Self {
            lines: out.len(),
            text: out.join("\n"),
            truncated: truncated || dropped > 0,
        }
    }

    /// `true` when the log has no lines.
    pub const fn is_empty(&self) -> bool {
        self.lines == 0
    }
}

/// Splits `JOB\tSTEP\tMESSAGE` into the step and the message.
fn split_prefix(line: &str) -> (Option<&str>, &str) {
    let mut parts = line.splitn(3, '\t');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_job), Some(step), Some(message)) => {
            let step = step.trim();
            (Some(step).filter(|step| !step.is_empty()), message)
        }
        _ => (None, line),
    }
}

/// Drops a leading `2026-12-13T10:00:00.1234567Z ` timestamp.
fn strip_timestamp(message: &str) -> &str {
    let message = message.trim_start_matches('\u{feff}');
    let Some((first, rest)) = message.split_once(' ') else {
        return if looks_like_timestamp(message) {
            ""
        } else {
            message
        };
    };
    if looks_like_timestamp(first) {
        rest
    } else {
        message
    }
}

fn looks_like_timestamp(token: &str) -> bool {
    let bytes = token.as_bytes();
    token.len() >= 20
        && token.ends_with('Z')
        && bytes.get(4) == Some(&b'-')
        && bytes.get(10) == Some(&b'T')
        && bytes.first().is_some_and(u8::is_ascii_digit)
}

/// Rewrites runner markers; `None` drops the line.
fn clean_message(message: &str) -> Option<String> {
    let message = message.trim_end();
    if message.starts_with("##[endgroup]") {
        return None;
    }
    if let Some(rest) = message.strip_prefix("##[group]") {
        return Some(format!("▸ {rest}"));
    }
    if let Some(rest) = message.strip_prefix("##[error]") {
        return Some(format!("Error: {rest}"));
    }
    if let Some(rest) = message.strip_prefix("##[warning]") {
        return Some(format!("Warning: {rest}"));
    }
    Some(message.to_owned())
}

/// Removes ANSI escape sequences (`ESC [ … letter`) and other control characters but tabs.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if ch.is_control() && ch != '\t' {
            continue;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{LOG_LINE_LIMIT, RunLog, strip_ansi};

    #[test]
    fn groups_lines_by_step_and_drops_timestamps() {
        let raw = "build\tSet up job\t2026-12-13T10:00:00.1234567Z Runner 2.3\n\
                   build\tRun tests\t2026-12-13T10:00:01.0000000Z ##[group]cargo test\n\
                   build\tRun tests\t2026-12-13T10:00:02.0000000Z \u{1b}[31mFAILED\u{1b}[0m\n\
                   build\tRun tests\t2026-12-13T10:00:03.0000000Z ##[endgroup]\n\
                   build\tRun tests\t2026-12-13T10:00:04.0000000Z ##[error]Process exited 101\n";
        let log = RunLog::from_gh(raw, false);
        assert_eq!(
            log.text,
            "── Set up job\nRunner 2.3\n── Run tests\n▸ cargo test\nFAILED\nError: Process exited 101"
        );
        assert_eq!(log.lines, 6);
        assert!(!log.truncated);
    }

    #[test]
    fn keeps_only_the_last_lines() {
        let raw = (0..LOG_LINE_LIMIT + 10)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let log = RunLog::from_gh(&raw, false);
        assert_eq!(log.lines, LOG_LINE_LIMIT);
        assert!(log.truncated);
        assert!(log.text.starts_with("line 10\n"));
        assert!(RunLog::from_gh("", true).truncated);
        assert!(RunLog::from_gh("", false).is_empty());
    }

    #[test]
    fn strips_escape_sequences_and_control_characters() {
        assert_eq!(strip_ansi("\u{1b}[1;32mok\u{1b}[0m\r"), "ok");
        assert_eq!(strip_ansi("a\tb"), "a\tb");
    }
}
