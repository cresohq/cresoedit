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

/// Removes ANSI escape sequences (`ESC [ … letter`, `ESC ] … ESC \` hyperlinks) and other
/// control characters but tabs.
///
/// `gh run view --log` prints the escape byte as the two characters `^[`, so caret sequences
/// (`^[[1;32m`, `^[]8;;url^[\`) are removed too, but only colors, erase and cursor-position
/// codes and whole hyperlinks: text such as the regex `^[[A-Z]` stays.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(ch) = rest.chars().next() {
        if ch == '\u{1b}' {
            rest = skip_escape(rest.get(1..).unwrap_or_default());
            continue;
        }
        if let Some(after) = rest.strip_prefix("^[")
            && let Some(skipped) = caret_csi_end(after).or_else(|| osc_end(after, "^[\\"))
        {
            rest = skipped;
            continue;
        }
        rest = rest.get(ch.len_utf8()..).unwrap_or_default();
        if ch.is_control() && ch != '\t' {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Skips the sequence after a real escape byte (`[ … final` or `] … ESC \`); a lone escape
/// byte is dropped.
fn skip_escape(after_esc: &str) -> &str {
    if after_esc.starts_with(']') {
        return osc_end(after_esc, "\u{1b}\\").unwrap_or_default();
    }
    let Some(body) = after_esc.strip_prefix('[') else {
        return after_esc;
    };
    body.find(|c: char| ('@'..='~').contains(&c))
        .map_or("", |index| body.get(index + 1..).unwrap_or_default())
}

/// The text after a caret CSI sequence, if `after` starts with one: `[`, digits/`;`/`?`, then a
/// color (`m`), erase (`K`, `J`), or cursor-position (`H`, `G`) letter.
fn caret_csi_end(after: &str) -> Option<&str> {
    let body = after.strip_prefix('[')?;
    let params = body
        .find(|c: char| !(c.is_ascii_digit() || c == ';' || c == '?'))
        .unwrap_or(body.len());
    let tail = body.get(params..)?;
    let final_char = tail.chars().next().filter(|c| "mKJHG".contains(*c))?;
    tail.get(final_char.len_utf8()..)
}

/// The text after an OSC sequence (`] … ST` or `] … BEL`), if `after` starts with a whole one.
fn osc_end<'a>(after: &'a str, terminator: &str) -> Option<&'a str> {
    let body = after.strip_prefix(']')?;
    let st = body.find(terminator).map(|index| (index, terminator.len()));
    let bel = body.find('\u{7}').map(|index| (index, 1));
    let (index, len) = match (st, bel) {
        (Some(st), Some(bel)) => Some(st.min(bel)),
        (st, bel) => st.or(bel),
    }?;
    body.get(index + len..)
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

    #[test]
    fn strips_caret_escape_sequences_printed_by_gh() {
        assert_eq!(
            strip_ansi("^[[1m^[[92m   Compiling^[[0m serde"),
            "   Compiling serde"
        );
        assert_eq!(
            strip_ansi("^[[36;1m./scripts/check.sh test^[[0m"),
            "./scripts/check.sh test"
        );
        assert_eq!(strip_ansi("^[[K"), "");
        // Text that only looks similar stays.
        assert_eq!(strip_ansi("a ^[ b ^[[ c ^[[1 d"), "a ^[ b ^[[ c ^[[1 d");
        assert_eq!(strip_ansi("x^y [1m"), "x^y [1m");
        assert_eq!(strip_ansi("grep -E '^[[A-Z]'"), "grep -E '^[[A-Z]'");
        assert_eq!(
            strip_ansi("see ^[]8;;https://e.x/a^[\\docs^[]8;;^[\\ now"),
            "see docs now"
        );
        assert_eq!(
            strip_ansi("\u{1b}]8;;https://e.x\u{1b}\\link\u{1b}]8;;\u{7}!"),
            "link!"
        );
        assert_eq!(strip_ansi("a ^[]unterminated"), "a ^[]unterminated");
        assert_eq!(strip_ansi("é\u{1b}[0mü"), "éü");
    }
}
