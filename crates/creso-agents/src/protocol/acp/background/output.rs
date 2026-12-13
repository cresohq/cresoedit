//! Where a background shell command writes its output, as Claude Code reports it.
//!
//! - Newer Claude ACP adapters name the file on the `async_task_*` update (`outputFilePath`).
//! - Claude Code itself names it in the `Bash` tool result of a command that went to the
//!   background: `… Output is being written to: /tmp/…/tasks/<task id>.output. …`. Older
//!   adapters only pass that text on, so the path is read from there.
//!
//! Codex streams its output instead; CresoEdit writes that to a file (`protocol/codex/background.rs`).
//! Grok Build names its file on its own notifications (`background/grok.rs`). Copilot and Qwen Code
//! name no output file, and Cursor reports no background commands at all.

use std::path::PathBuf;

use serde_json::Value;

/// File extension Claude Code gives a background task's output file.
pub(super) const OUTPUT_SUFFIX: &str = ".output";

/// Directory name that holds the output files of background tasks.
const TASKS_DIR: &str = "tasks";

/// The output file named on an `async_task_*` update, if any.
pub(super) fn output_file_field(update: &Value) -> Option<PathBuf> {
    ["outputFilePath", "output_file"]
        .iter()
        .find_map(|key| update.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// Background task output files named in a tool result text, with the task ID each belongs to.
///
/// A path ends in `tasks/<task id>.output`, followed by a sentence period, whitespace, or the
/// end of the text. It starts after the nearest `": "` on the same line (Claude Code writes
/// `Output is being written to: <path>`), so it may contain spaces. Paths that are not
/// absolute are skipped.
pub(super) fn task_output_paths(text: &str) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let mut previous_end = 0;
    for (suffix_start, _) in text.match_indices(OUTPUT_SUFFIX) {
        let end = suffix_start + OUTPUT_SUFFIX.len();
        if end <= previous_end || !ends_path(text.get(end..).unwrap_or_default()) {
            continue;
        }
        let Some((task_id, path)) = path_ending_at(text, previous_end, suffix_start, end) else {
            continue;
        };
        found.push((task_id.to_owned(), PathBuf::from(path)));
        previous_end = end;
    }
    found
}

/// Whether the text after `.output` ends the path: nothing, whitespace, or a sentence period.
fn ends_path(rest: &str) -> bool {
    let mut chars = rest.chars();
    match chars.next() {
        None => true,
        Some(c) if c.is_whitespace() => true,
        Some('.') => chars
            .next()
            .is_none_or(|next| !(next.is_alphanumeric() || next == '_')),
        Some(_) => false,
    }
}

/// The task ID and full path of the output path whose `.output` starts at `suffix_start`.
fn path_ending_at(
    text: &str,
    floor: usize,
    suffix_start: usize,
    end: usize,
) -> Option<(&str, &str)> {
    let before = text.get(..suffix_start)?;
    let separator = before.rfind(['/', '\\'])?;
    let task_id = before.get(separator + 1..)?;
    if task_id.is_empty() || task_id.contains(char::is_whitespace) {
        return None;
    }
    let dir = before.get(..separator)?;
    let dir_name_start = dir.rfind(['/', '\\'])? + 1;
    if dir.get(dir_name_start..)? != TASKS_DIR {
        return None;
    }
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    let search_from = line_start.max(floor);
    let start = text
        .get(search_from..dir_name_start)?
        .rfind(": ")
        .map(|colon| search_from + colon + 2)?;
    let path = text.get(start..end)?;
    is_absolute(path).then_some((task_id, path))
}

/// An absolute POSIX path, Windows drive path, or UNC path.
const fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    match bytes {
        [b'/', ..] | [b'\\', b'\\', ..] => true,
        [drive, b':', b'/' | b'\\', ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
