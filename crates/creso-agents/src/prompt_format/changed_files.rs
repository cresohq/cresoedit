//! The "Files already changed in this chat" section of a history handoff.

use std::fmt::Write as _;

/// Most files listed in a handoff; the rest are summarized as "…and N more".
pub const HANDOFF_CHANGED_FILES_LIMIT: usize = 50;

/// One file the earlier conversation changed, as told to a new agent session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandoffFileChange {
    /// Path relative to the project root.
    pub path: String,
    /// Lines added by the chat's changes.
    pub lines_added: usize,
    /// Lines removed by the chat's changes.
    pub lines_removed: usize,
    /// Some change could not be counted, so there are more changed lines than the counts say.
    pub lines_incomplete: bool,
    /// The turns that changed the file, e.g. `turn 2 ("Fix the parser")`.
    pub sources: Vec<String>,
    /// Some change could not be attributed to an agent turn (shell command, editor save).
    pub unknown_source: bool,
}

/// Formats the section listing `files`, capped at [`HANDOFF_CHANGED_FILES_LIMIT`] entries.
/// Returns `None` when there are no files, so the handoff stays unchanged.
pub(super) fn format_changed_files_section(files: &[HandoffFileChange]) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let mut out = String::from(
        "--- Files already changed in this chat ---\n\
         Recorded by CresoEdit's local history while this chat's earlier turns ran (best effort; \
         lines added/removed). Build on this work instead of redoing or undoing it. Run \
         `git diff` for the complete working-tree changes, which can also include the user's \
         own edits.\n",
    );
    for file in files.iter().take(HANDOFF_CHANGED_FILES_LIMIT) {
        let mut sources: Vec<&str> = file.sources.iter().map(String::as_str).collect();
        if file.unknown_source || sources.is_empty() {
            sources.push("unknown source");
        }
        let _ = writeln!(
            out,
            "- {} (+{}/-{}{}): {}",
            single_line(&file.path),
            file.lines_added,
            file.lines_removed,
            if file.lines_incomplete {
                ", some changes not counted"
            } else {
                ""
            },
            single_line(&sources.join(", ")),
        );
    }
    let more = files.len().saturating_sub(HANDOFF_CHANGED_FILES_LIMIT);
    if more > 0 {
        let _ = writeln!(out, "…and {more} more");
    }
    out.push_str("--- end files already changed ---\n\n");
    Some(out)
}

/// Keeps every entry on one line, whatever the path or prompt excerpt contains.
fn single_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests;
