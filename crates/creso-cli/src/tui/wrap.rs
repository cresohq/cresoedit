//! Breaks styled text into terminal lines.
//!
//! The transcript is wrapped here, not by the terminal widget, so its height is known exactly
//! and finished parts never have to be wrapped again.

use std::ops::Range;

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar as _;

/// Spaces shown for a tab, which terminals would otherwise drop or align on their own.
const TAB: &str = "    ";

/// Text without line breaks, each character with its style.
#[derive(Debug, Clone, Default)]
pub(super) struct Styled {
    chars: Vec<(char, Style)>,
}

impl Styled {
    pub(super) fn new(text: &str, style: Style) -> Self {
        let mut styled = Self::default();
        styled.push(text, style);
        styled
    }

    pub(super) fn push(&mut self, text: &str, style: Style) {
        for ch in text.chars() {
            if ch == '\t' {
                self.chars.extend(TAB.chars().map(|space| (space, style)));
            } else {
                self.chars.push((ch, style));
            }
        }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub(super) fn width(&self) -> usize {
        self.chars.iter().map(|(ch, _)| char_width(*ch)).sum()
    }

    /// Breaks at spaces, and inside a word only when it is longer than a line.
    pub(super) fn wrap(&self, width: usize) -> Vec<Line<'static>> {
        self.break_into(width, true)
    }

    /// Breaks exactly at the edge, so code keeps every space.
    pub(super) fn wrap_exact(&self, width: usize) -> Vec<Line<'static>> {
        self.break_into(width, false)
    }

    fn break_into(&self, width: usize, at_spaces: bool) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let mut start = 0;
        while start < self.chars.len() {
            let (end, next) = self.next_break(start, width.max(1), at_spaces);
            lines.push(self.line(start..end));
            start = next;
        }
        if lines.is_empty() {
            lines.push(Line::default());
        }
        lines
    }

    /// End of the line that starts at `start`, and where the next one starts.
    fn next_break(&self, start: usize, width: usize, at_spaces: bool) -> (usize, usize) {
        let mut used = 0;
        let mut space = None;
        let mut has_word = false;
        for (index, (ch, _)) in self.chars.iter().enumerate().skip(start) {
            let wide = char_width(*ch);
            if used + wide > width && index > start {
                if !at_spaces {
                    return (index, index);
                }
                if *ch == ' ' {
                    return (index, self.skip_spaces(index));
                }
                return space.map_or((index, index), |at| (at, self.skip_spaces(at)));
            }
            if *ch != ' ' {
                has_word = true;
            } else if has_word {
                space = Some(index);
            }
            used += wide;
        }
        (self.chars.len(), self.chars.len())
    }

    fn skip_spaces(&self, from: usize) -> usize {
        self.chars
            .iter()
            .enumerate()
            .skip(from)
            .find(|(_, (ch, _))| *ch != ' ')
            .map_or(self.chars.len(), |(index, _)| index)
    }

    fn line(&self, range: Range<usize>) -> Line<'static> {
        let mut spans: Vec<Span<'static>> = Vec::new();
        for (ch, style) in self.chars.get(range).unwrap_or_default() {
            match spans.last_mut() {
                Some(span) if span.style == *style => span.content.to_mut().push(*ch),
                _ => spans.push(Span::styled(ch.to_string(), *style)),
            }
        }
        Line::from(spans)
    }
}

fn char_width(ch: char) -> usize {
    ch.width().unwrap_or(0)
}

/// Puts `first` in front of the first line and `rest` in front of the others.
pub(super) fn with_prefix(
    lines: Vec<Line<'static>>,
    first: &Span<'static>,
    rest: &Span<'static>,
) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .enumerate()
        .map(|(index, mut line)| {
            let prefix = if index == 0 { first } else { rest };
            line.spans.insert(0, prefix.clone());
            line
        })
        .collect()
}

#[cfg(test)]
mod tests;
