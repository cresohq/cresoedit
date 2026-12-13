//! Bracket nesting depth for bracket pair colors.
//!
//! [`BracketDepthCache`] remembers the scanner state (open bracket count, and whether a string or
//! comment is open) at the start of each line it has seen. Coloring the visible lines only scans
//! those lines plus any lines between the last known line start and the viewport. An edit drops
//! the states after its first line, so the next query rescans from there instead of from the top.
//!
//! Brackets inside strings and comments are skipped using small per-language lexical rules.

pub(crate) mod rules;
pub(crate) mod scan;

use std::ops::Range;

use ropey::{LineType, Rope};

use crate::LanguageId;
use rules::{Rules, rules_for};
use scan::{LineEvent, LineState, scan_line};

/// A bracket in code with its nesting level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BracketToken {
    /// Byte offset of the bracket in the document.
    pub offset: usize,
    /// Number of brackets open around it (`0` at top level). A pair shares one level.
    pub level: u32,
    /// A closing bracket with nothing open to close.
    pub unmatched: bool,
}

/// Per-buffer cache of the bracket scanner state at line starts.
#[derive(Debug, Clone)]
pub struct BracketDepthCache {
    rules: &'static Rules,
    /// `starts[i]` is the state at the start of line `i`; known for `i < starts.len()`.
    starts: Vec<LineState>,
    line: Vec<u8>,
}

impl BracketDepthCache {
    /// Creates an empty cache for `language`, or `None` when brackets are not colored in it
    /// (plain text, Markdown, and markup languages).
    pub fn for_language(language: LanguageId) -> Option<Self> {
        rules_for(language).map(|rules| Self {
            rules,
            starts: vec![LineState::default()],
            line: Vec::new(),
        })
    }

    /// Number of line starts whose state is known.
    #[cfg(test)]
    pub(crate) const fn known_lines(&self) -> usize {
        self.starts.len()
    }

    /// Forgets every line start after `line`, the first line an edit touched. The start of
    /// `line` itself only depends on the lines above it and stays valid.
    pub fn invalidate_from_line(&mut self, line: usize) {
        self.starts.truncate(line.saturating_add(1));
    }

    /// Forgets everything, for example after the whole text was replaced.
    pub fn clear(&mut self) {
        self.starts.truncate(1);
    }

    /// Appends the brackets in code whose offsets lie in `range` to `out`, in document order.
    pub fn brackets_in(&mut self, text: &Rope, range: Range<usize>, out: &mut Vec<BracketToken>) {
        let len = text.len();
        let range = range.start.min(len)..range.end.min(len);
        if range.is_empty() {
            return;
        }
        let first = text.byte_to_line_idx(range.start, LineType::LF);
        let last = text.byte_to_line_idx(range.end - 1, LineType::LF);
        self.extend_to(text, first);
        let Some(mut state) = self.starts.get(first).copied() else {
            return;
        };
        for line in first..=last {
            let line_start = text.line_to_byte_idx(line, LineType::LF);
            self.load_line(text, line);
            scan_line(self.rules, &self.line, &mut state, |event| {
                let LineEvent::Bracket(bracket) = event else {
                    return;
                };
                let offset = line_start + bracket.column;
                if range.contains(&offset) {
                    out.push(BracketToken {
                        offset,
                        level: bracket.level,
                        unmatched: bracket.unmatched,
                    });
                }
            });
            if self.starts.len() == line + 1 {
                self.starts.push(state);
            }
        }
    }

    /// Makes the start state of `target` known by scanning from the last known line start.
    fn extend_to(&mut self, text: &Rope, target: usize) {
        while self.starts.len() <= target {
            let line = self.starts.len() - 1;
            let Some(mut state) = self.starts.last().copied() else {
                return;
            };
            self.load_line(text, line);
            scan_line(self.rules, &self.line, &mut state, |_| {});
            self.starts.push(state);
        }
    }

    fn load_line(&mut self, text: &Rope, line: usize) {
        self.line.clear();
        for chunk in text.line(line, LineType::LF).chunks() {
            self.line.extend_from_slice(chunk.as_bytes());
        }
    }

    #[cfg(test)]
    fn starts(&self) -> &[LineState] {
        &self.starts
    }
}

#[cfg(test)]
mod tests;
