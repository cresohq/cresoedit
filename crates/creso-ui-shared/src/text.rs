//! Text of labels and dialogs.

use std::fmt::{Display, Write as _};
use std::path::Path;

/// Truncates `summary` to at most `max_chars` characters, appending `…` when trimmed.
pub fn truncate_summary(summary: &str, max_chars: usize) -> String {
    let trimmed = summary.trim();
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = trimmed.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let mut shortened: String = prefix.chars().take(max_chars.saturating_sub(1)).collect();
        while shortened.ends_with(' ') {
            shortened.pop();
        }
        shortened.push('…');
        shortened
    } else {
        prefix
    }
}

/// One line per skipped file with its reason.
pub fn describe_conflicts<'a, R: Display>(
    conflicts: impl IntoIterator<Item = (&'a Path, R)>,
) -> String {
    let mut list = String::new();
    for (path, reason) in conflicts {
        let _ = writeln!(list, "{} — {reason}", path.display());
    }
    list
}

#[cfg(test)]
mod tests {
    use super::truncate_summary;

    #[test]
    fn truncates_long_summaries_cleanly() {
        assert_eq!(truncate_summary("  short msg  ", 20), "short msg");
        assert_eq!(truncate_summary("hello world", 8), "hello w…");
        assert_eq!(truncate_summary("hello   world", 8), "hello…");
    }
}
