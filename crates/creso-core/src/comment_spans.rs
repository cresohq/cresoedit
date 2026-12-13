//! Comment ranges of source lines, for tools that only look at comments (the TODO Explorer).
//!
//! Uses the same small per-language lexical rules as bracket pair colors, so strings are
//! skipped and block comments carry across lines.

use std::ops::Range;

use crate::LanguageId;
use crate::bracket_depth::rules::{Rules, comment_rules_for, generic_comment_rules};
use crate::bracket_depth::scan::{LineEvent, LineState, scan_line};

/// Finds the comments in the lines of one file, fed in order from the first line.
#[derive(Debug, Clone)]
pub struct CommentScanner {
    rules: &'static Rules,
    state: LineState,
}

impl CommentScanner {
    /// A scanner for `language`, or `None` for prose (Markdown and plain text), where the whole
    /// text counts.
    pub fn for_language(language: LanguageId) -> Option<Self> {
        comment_rules_for(language).map(Self::with_rules)
    }

    /// A scanner for a file of an unknown language: `//` and `#` line comments (after
    /// whitespace or at the start of a line), `/* */` block comments, and `"` strings.
    pub fn generic() -> Self {
        Self::with_rules(generic_comment_rules())
    }

    fn with_rules(rules: &'static Rules) -> Self {
        Self {
            rules,
            state: LineState::default(),
        }
    }

    /// Replaces `out` with the byte ranges of the comments in `line` (without its line break),
    /// delimiters included, and moves on to the next line.
    pub fn comments_in_line(&mut self, line: &[u8], out: &mut Vec<Range<usize>>) {
        out.clear();
        scan_line(self.rules, line, &mut self.state, |event| {
            if let LineEvent::Comment(range) = event {
                out.push(range);
            }
        });
    }
}

#[cfg(test)]
mod tests;
