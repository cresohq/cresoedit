//! Size and line-length thresholds that keep large files and minified/dump files responsive.
//!
//! Files that exceed these bounds (such as 30 MB SQL dumps with 6 KB–69 KB lines or minified
//! bundles) automatically degrade expensive optional features—Wasm Tree-sitter highlighting,
//! subprocess color scanning, full-file URL/occurrence decorations, and Git diffing—while keeping
//! editing, navigation, and search fast.

/// Maximum document byte length eligible for Wasm Tree-sitter syntax highlighting (2 MiB).
pub const MAX_SYNTAX_HIGHLIGHT_BYTES: usize = 2 * 1024 * 1024;

/// Maximum single-line byte length eligible for Wasm Tree-sitter syntax highlighting (16 KiB).
pub const MAX_SYNTAX_HIGHLIGHT_LINE_BYTES: usize = 16 * 1024;

/// Maximum document byte length eligible for color-picker subprocess scanning (512 KiB).
///
/// Matches a single extension scan chunk so opening or editing a large file never fans out into
/// dozens of sequential OS subprocesses.
pub const MAX_COLOR_PREVIEW_BYTES: usize = 512 * 1024;

/// Maximum document byte length eligible for automatic URL underline decorations (1 MiB).
pub const MAX_URL_SCAN_BYTES: usize = 1024 * 1024;

/// Maximum number of URL underline decorations registered in a single editor buffer.
pub const MAX_URL_DECORATIONS: usize = 2_000;

/// Maximum document byte length eligible for automatic selection-occurrence highlighting (2 MiB).
pub const MAX_SELECTION_OCCURRENCE_BYTES: usize = 2 * 1024 * 1024;

/// Maximum number of selection-occurrence highlight decorations registered per buffer.
pub const MAX_SELECTION_OCCURRENCES: usize = 500;

/// Maximum document byte length eligible for symbol hover/definition extraction (2 MiB).
pub const MAX_SYMBOL_NAVIGATION_BYTES: usize = 2 * 1024 * 1024;

/// Maximum active buffer byte length scanned for buffer-word completions (2 MiB).
pub const MAX_COMPLETION_ACTIVE_BYTES: usize = 2 * 1024 * 1024;

/// Maximum background open-tab byte length scanned for cross-tab word completions (1 MiB).
pub const MAX_COMPLETION_TAB_BYTES: usize = 1024 * 1024;

/// Maximum document byte length eligible for live Git gutter/blame diffs (2 MiB).
pub const MAX_GUTTER_DIFF_BYTES: usize = 2 * 1024 * 1024;

/// Maximum document byte length scanned for Git conflict markers in the editor (2 MiB).
pub const MAX_CONFLICT_SCAN_BYTES: usize = 2 * 1024 * 1024;

/// Returns `true` when a document of `byte_len` and `max_line_bytes` should fall back to plain
/// text rendering instead of Wasm Tree-sitter syntax highlighting.
#[must_use]
pub const fn exceeds_syntax_highlight_limits(byte_len: usize, max_line_bytes: usize) -> bool {
    byte_len > MAX_SYNTAX_HIGHLIGHT_BYTES || max_line_bytes > MAX_SYNTAX_HIGHLIGHT_LINE_BYTES
}

/// Returns `true` when `rope` is in large-file mode: too big or with a line too long for syntax
/// highlighting. Optional overviews such as the editor minimap are off for these files.
///
/// Stops at the first line over the limit, but scans every line of a normal file, so call it
/// off the UI thread.
#[must_use]
pub fn rope_exceeds_syntax_highlight_limits(rope: &ropey::Rope) -> bool {
    rope.len() > MAX_SYNTAX_HIGHLIGHT_BYTES
        || rope
            .lines(ropey::LineType::LF)
            .any(|line| line.len() > MAX_SYNTAX_HIGHLIGHT_LINE_BYTES)
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_SYNTAX_HIGHLIGHT_BYTES, MAX_SYNTAX_HIGHLIGHT_LINE_BYTES,
        exceeds_syntax_highlight_limits, rope_exceeds_syntax_highlight_limits,
    };

    #[test]
    fn rope_guard_flags_long_lines_and_huge_files() {
        let normal = ropey::Rope::from_str("fn main() {}\nlet x = 1;\n");
        assert!(!rope_exceeds_syntax_highlight_limits(&normal));
        let minified = ropey::Rope::from_str(&format!(
            "a\n{}\n",
            "x".repeat(MAX_SYNTAX_HIGHLIGHT_LINE_BYTES + 1)
        ));
        assert!(rope_exceeds_syntax_highlight_limits(&minified));
        let huge = ropey::Rope::from_str(&"0123456789\n".repeat(MAX_SYNTAX_HIGHLIGHT_BYTES / 10));
        assert!(rope_exceeds_syntax_highlight_limits(&huge));
    }

    #[test]
    fn syntax_highlight_guard_allows_normal_files_and_catches_dumps_or_minified_lines() {
        assert!(!exceeds_syntax_highlight_limits(128 * 1024, 160));
        assert!(!exceeds_syntax_highlight_limits(
            MAX_SYNTAX_HIGHLIGHT_BYTES,
            MAX_SYNTAX_HIGHLIGHT_LINE_BYTES
        ));
        assert!(exceeds_syntax_highlight_limits(
            MAX_SYNTAX_HIGHLIGHT_BYTES + 1,
            80
        ));
        assert!(exceeds_syntax_highlight_limits(
            64 * 1024,
            MAX_SYNTAX_HIGHLIGHT_LINE_BYTES + 1
        ));
    }
}
