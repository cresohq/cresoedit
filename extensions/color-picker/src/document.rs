//! One open file: its text and its color literals, kept current with every change.
//!
//! A change rescans only the lines it touches and one line on either side; colors after it move
//! along. Large batches of edits and whole-text replacements rescan everything.

use std::ops::Range;

use creso_extension_api::language::{ChangedParams, ColorDecoration, MAX_COLORS};

use crate::color_literals::find_color_literals;

/// Files larger than this get no colors, like before the extension API: a scan of a huge file
/// on every change costs more than the swatches are worth.
pub(crate) const MAX_SCAN_BYTES: usize = 512 * 1024;
/// More edits than this in one message rescan the whole text instead of each edit's lines.
const MAX_INCREMENTAL_EDITS: usize = 64;

#[derive(Debug, Default)]
pub(crate) struct Document {
    text: String,
    /// In increasing order; empty while the text is larger than [`MAX_SCAN_BYTES`].
    colors: Vec<ColorDecoration>,
}

impl Document {
    pub(crate) fn new(text: String) -> Self {
        let mut document = Self {
            text,
            colors: Vec::new(),
        };
        document.rescan();
        document
    }

    /// The colors for a report, at most [`MAX_COLORS`].
    pub(crate) fn colors(&self) -> Vec<ColorDecoration> {
        self.colors.iter().take(MAX_COLORS).cloned().collect()
    }

    /// Applies a change message and updates the colors.
    pub(crate) fn apply(&mut self, changed: ChangedParams) -> Result<(), String> {
        let mut full = changed.text.is_some();
        if let Some(whole) = changed.text {
            self.text = whole;
        }
        let was_scanned = self.text.len() <= MAX_SCAN_BYTES;
        full |= !was_scanned;
        full |= changed.changes.len() > MAX_INCREMENTAL_EDITS;
        for change in changed.changes {
            let inserted = change.text.ok_or("Expected the inserted text")?;
            if self.text.get(change.range.clone()).is_none() {
                return Err("A change does not fit the text".into());
            }
            self.text.replace_range(change.range.clone(), &inserted);
            // Over the limit, the colors are gone: only a full scan brings them back.
            full |= self.text.len() > MAX_SCAN_BYTES;
            if !full {
                self.update(&change.range, inserted.len());
            }
        }
        if self.text.len() != changed.length {
            return Err("The text got out of step with the editor".into());
        }
        if full {
            self.rescan();
        }
        Ok(())
    }

    /// Scans the whole text.
    fn rescan(&mut self) {
        self.colors = if self.text.len() <= MAX_SCAN_BYTES {
            scan(&self.text, 0..self.text.len())
        } else {
            Vec::new()
        };
    }

    /// Updates the colors for one edit already applied to the text: `range` of the previous
    /// text became `new_len` bytes.
    fn update(&mut self, range: &Range<usize>, new_len: usize) {
        let removed = range.end - range.start;
        self.colors.retain_mut(|color| {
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
        let mut window = self.lines_around(range.start..range.start + new_len);
        // Colors that reach into the window are scanned again with it.
        loop {
            let first = self
                .colors
                .partition_point(|color| color.range.end <= window.start);
            let last = self
                .colors
                .partition_point(|color| color.range.start < window.end);
            let Some(touching) = self
                .colors
                .get(first..last)
                .filter(|found| !found.is_empty())
            else {
                break;
            };
            let covered = touching.iter().fold(window.clone(), |covered, color| {
                covered.start.min(color.range.start)..covered.end.max(color.range.end)
            });
            self.colors.drain(first..last);
            let snapped = self.lines_around_exact(covered);
            if snapped == window {
                break;
            }
            window = snapped;
        }
        let found = scan(&self.text, window.clone());
        let at = self
            .colors
            .partition_point(|color| color.range.start < window.start);
        self.colors.splice(at..at, found);
    }

    /// Whole lines around `range`, plus one line before and after.
    fn lines_around(&self, range: Range<usize>) -> Range<usize> {
        let start = self.line_start(range.start);
        let start = start.checked_sub(1).map_or(0, |end| self.line_start(end));
        let end = self.line_end(range.end);
        let end = if end < self.text.len() {
            self.line_end(end)
        } else {
            end
        };
        start..end
    }

    /// Whole lines around `range`.
    fn lines_around_exact(&self, range: Range<usize>) -> Range<usize> {
        let at_line_start = range.end == 0
            || self
                .text
                .as_bytes()
                .get(range.end - 1)
                .is_some_and(|byte| *byte == b'\n');
        let end = if at_line_start {
            range.end
        } else {
            self.line_end(range.end)
        };
        self.line_start(range.start)..end
    }

    /// Start of the line that contains `offset`.
    fn line_start(&self, offset: usize) -> usize {
        self.text
            .get(..offset)
            .and_then(|before| before.rfind('\n'))
            .map_or(0, |newline| newline + 1)
    }

    /// End of the line that contains `offset`, after its line break.
    fn line_end(&self, offset: usize) -> usize {
        self.text
            .get(offset..)
            .and_then(|after| after.find('\n'))
            .map_or(self.text.len(), |newline| offset + newline + 1)
    }
}

/// The colors in `range` of `text`, which starts and ends on line boundaries.
fn scan(text: &str, range: Range<usize>) -> Vec<ColorDecoration> {
    let offset = range.start;
    text.get(range).map_or_else(Vec::new, |part| {
        find_color_literals(part)
            .into_iter()
            .map(|color| {
                ColorDecoration::new(
                    color.range.start + offset..color.range.end + offset,
                    [color.red, color.green, color.blue, color.alpha],
                )
            })
            .collect()
    })
}

#[cfg(test)]
pub(crate) mod tests;
