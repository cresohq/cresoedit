//! The color literals of one open document: replaced by reports, moved along with edits.

use std::ops::Range;

use creso_core::Rope;
use creso_extension_api::language::ColorDecoration;
use creso_extension_api::language::colors::validate_colors;

/// Color literals of one document, in increasing order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentColors {
    items: Vec<ColorDecoration>,
}

impl DocumentColors {
    /// The colors, in increasing order and without overlaps.
    pub fn items(&self) -> &[ColorDecoration] {
        &self.items
    }

    /// Whether there are no colors.
    pub const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Replaces the colors with a checked report's. Returns whether anything changed.
    pub fn replace(&mut self, items: Vec<ColorDecoration>) -> bool {
        if self.items == items {
            return false;
        }
        self.items = items;
        true
    }

    /// Removes every color. Returns whether there were any.
    pub fn clear(&mut self) -> bool {
        let had = !self.items.is_empty();
        self.items.clear();
        had
    }

    /// Moves the colors for one edit: `range` of the previous text became `new_len` bytes.
    /// Colors the edit touches are dropped until the next report; an insertion right at the
    /// start or end of a literal touches it too, because it may extend the literal.
    pub fn edit(&mut self, range: &Range<usize>, new_len: usize) {
        let removed = range.end - range.start;
        self.items.retain_mut(|color| {
            if color.range.end < range.start {
                return true;
            }
            if color.range.start > range.end {
                color.range.start = color.range.start - removed + new_len;
                color.range.end = color.range.end - removed + new_len;
                return true;
            }
            false
        });
    }

    /// The color whose literal contains `offset`.
    pub fn at(&self, offset: usize) -> Option<&ColorDecoration> {
        let index = self
            .items
            .partition_point(|color| color.range.end <= offset);
        self.items
            .get(index)
            .filter(|color| color.range.contains(&offset))
    }
}

/// Checks reported colors against the text of their revision: limits, order and character
/// boundaries.
///
/// # Errors
/// Names the broken rule.
pub fn check_colors(colors: &[ColorDecoration], text: &Rope) -> Result<(), &'static str> {
    validate_colors(colors, text.len())?;
    if colors.iter().all(|color| {
        text.is_char_boundary(color.range.start) && text.is_char_boundary(color.range.end)
    }) {
        Ok(())
    } else {
        Err("color range splits a character")
    }
}

#[cfg(test)]
mod tests;
