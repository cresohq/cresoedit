//! Guesses the indentation width of a space-indented file.
//!
//! Used for the editor's indent guides, so each guide sits on an indentation
//! level of the file rather than on the editor's tab size.

use std::borrow::Cow;
use std::collections::BTreeMap;

use ropey::{LineType, Rope};

/// Lines sampled from the start of a file. Keeps detection cheap on huge files.
pub const INDENT_DETECT_MAX_LINES: usize = 5_000;

/// Smallest and largest indentation width that detection reports.
const WIDTHS: std::ops::RangeInclusive<usize> = 2..=8;

/// Returns the indentation width of space-indented text, if it can tell.
///
/// Looks at the change in leading spaces between consecutive non-blank lines
/// and picks the most common step between 2 and 8 columns (the smaller one on
/// a tie). Returns `None` when tab-indented lines outnumber space-indented
/// ones (tabs are drawn at the tab size), or when no line is indented.
/// Only the first [`INDENT_DETECT_MAX_LINES`] lines are read.
pub fn detect_indent_width<S: AsRef<str>>(lines: impl IntoIterator<Item = S>) -> Option<usize> {
    let mut steps: BTreeMap<usize, usize> = BTreeMap::new();
    let mut tab_lines = 0usize;
    let mut space_lines = 0usize;
    let mut previous: Option<usize> = None;

    for line in lines.into_iter().take(INDENT_DETECT_MAX_LINES) {
        let content = line.as_ref().trim_end_matches(['\r', '\n']);
        if content.trim().is_empty() {
            continue;
        }
        let rest = content.trim_start_matches([' ', '\t']);
        let spaces = content.len() - rest.len();
        if content
            .chars()
            .take_while(|ch| matches!(ch, ' ' | '\t'))
            .any(|ch| ch == '\t')
        {
            tab_lines += 1;
            previous = None;
            continue;
        }
        if spaces > 0 {
            space_lines += 1;
        }
        // ` * …` continues a block comment one column in; it is no level.
        if rest.starts_with('*') && spaces % 2 == 1 {
            continue;
        }
        if let Some(before) = previous {
            let step = spaces.abs_diff(before);
            if WIDTHS.contains(&step) {
                *steps.entry(step).or_default() += 1;
            }
        }
        previous = Some(spaces);
    }

    if tab_lines > space_lines {
        return None;
    }
    steps
        .into_iter()
        .max_by(|(width_a, count_a), (width_b, count_b)| {
            count_a.cmp(count_b).then(width_b.cmp(width_a))
        })
        .map(|(width, _)| width)
}

/// [`detect_indent_width`] over the first lines of a rope, borrowing lines
/// that sit in one chunk.
pub fn detect_rope_indent_width(rope: &Rope) -> Option<usize> {
    detect_indent_width(
        rope.lines(LineType::LF)
            .take(INDENT_DETECT_MAX_LINES)
            .map(|line| {
                line.as_str()
                    .map_or_else(|| Cow::Owned(line.to_string()), Cow::Borrowed)
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::{detect_indent_width, detect_rope_indent_width};
    use proptest::prelude::*;
    use ropey::Rope;

    fn detect(text: &str) -> Option<usize> {
        detect_indent_width(text.lines())
    }

    #[test]
    fn detects_common_widths() {
        assert_eq!(
            detect("fn a() {\n    b();\n    if c {\n        d();\n    }\n}\n"),
            Some(4)
        );
        assert_eq!(detect("a:\n  b:\n    c: 1\n  d: 2\n"), Some(2));
        assert_eq!(detect("x\n   y\n      z\n"), Some(3));
    }

    #[test]
    fn unindented_or_empty_text_is_unknown() {
        assert_eq!(detect(""), None);
        assert_eq!(detect("a\nb\n\nc\n"), None);
    }

    #[test]
    fn tab_indented_text_is_left_to_the_tab_size() {
        assert_eq!(
            detect("func a() {\n\tb()\n\tif c {\n\t\td()\n\t}\n}\n"),
            None
        );
    }

    #[test]
    fn block_comment_continuations_are_ignored() {
        let text = "/**\n * Docs.\n * More.\n */\nfn a() {\n    b();\n}\n";
        assert_eq!(detect(text), Some(4));
    }

    #[test]
    fn blank_and_crlf_lines_do_not_break_runs() {
        assert_eq!(detect("a {\r\n\r\n  b {\r\n    c\r\n  }\r\n}\r\n"), Some(2));
    }

    #[test]
    fn rope_detection_matches_text_detection() {
        let text = "fn a() {\n    b();\n    if c {\n        d();\n    }\n}\n".repeat(400);
        assert_eq!(
            detect_rope_indent_width(&Rope::from(text.as_str())),
            Some(4)
        );
        assert_eq!(detect_rope_indent_width(&Rope::new()), None);
    }

    #[test]
    fn ties_prefer_the_smaller_width() {
        assert_eq!(detect("a\n  b\n      c\n"), Some(2));
    }

    proptest! {
        #[test]
        fn nested_blocks_report_their_width(width in 2usize..=8, depths in proptest::collection::vec(0usize..6, 1..40)) {
            // Build properly nested blocks: each line goes one level deeper or back out.
            let mut lines = vec![String::from("root")];
            let mut depth = 0usize;
            for target in depths {
                while depth < target {
                    depth += 1;
                    lines.push(format!("{}open", " ".repeat(depth * width)));
                }
                while depth > target {
                    depth -= 1;
                    lines.push(format!("{}close", " ".repeat(depth * width)));
                }
            }
            let detected = detect_indent_width(lines.iter().map(String::as_str));
            if lines.len() > 1 {
                prop_assert_eq!(detected, Some(width));
            } else {
                prop_assert_eq!(detected, None);
            }
        }
    }
}
