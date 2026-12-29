//! What the editor keeps for every line of a text: its length and where it wraps.
//!
//! A text has as many of these as lines, so a file of a few hundred thousand lines lives or dies
//! by their size. Counts are 32 bits wide, and rows are stored as the places between them: most
//! lines have one row and then need no allocation.

use std::ops::Range;

use ropey::Rope;
use smallvec::SmallVec;
use sum_tree::Bias;

use super::wrap_width::WidthRange;
use crate::input::RopeExt as _;

/// A line and the rows it is wrapped into.
#[derive(Debug, Clone)]
pub(crate) struct LineItem {
    /// The byte length of the line, without the end `\n`.
    len: u32,
    /// Number of leading characters of the line reserved as indentation for continuation wrapped
    /// lines, when [`super::WrappingIndent::Same`] is used.
    ///
    /// Zero when [`super::WrappingIndent::None`] is used or the line is not wrapped.
    pub(crate) indent: u32,
    /// Where each row but the first one starts, as byte offsets in the line.
    breaks: Box<[u32]>,
    /// Width-only reuse is valid only while every measured fit decision stays unchanged.
    pub(super) valid_widths: WidthRange,
    /// The wrapper's generation when the line was wrapped. A lower one than the wrapper's
    /// means the line still waits to be wrapped at the current width, and keeps its old rows,
    /// or rows estimated from its length, until then.
    pub(super) generation: u32,
}

impl LineItem {
    /// A line of `len` bytes with rows that start at zero and at each of `breaks`, in order.
    pub(super) fn new(
        len: usize,
        indent: u32,
        breaks: &[usize],
        valid_widths: WidthRange,
        generation: u32,
    ) -> Self {
        Self {
            len: narrow(len),
            indent,
            breaks: breaks
                .iter()
                // A break at the end would add an empty row.
                .filter(|&&start| start < len)
                .map(|&start| narrow(start))
                .collect(),
            valid_widths,
            generation,
        }
    }

    /// This line, which starts at `line_start` in `text`, with rows of `bytes_per_row` bytes cut
    /// at character boundaries: an estimate until it is wrapped, so it fits no width.
    pub(super) fn estimated(&self, text: &Rope, line_start: usize, bytes_per_row: usize) -> Self {
        let len = self.len();
        let mut breaks = SmallVec::<[usize; 8]>::new();
        let mut start = 0;
        while len - start > bytes_per_row {
            let mut end =
                text.clip_offset(line_start + start + bytes_per_row, Bias::Left) - line_start;
            if end <= start {
                // A character longer than a row.
                end = text.clip_offset(line_start + start + 1, Bias::Right) - line_start;
            }
            breaks.push(end);
            start = end;
        }
        Self::new(len, 0, &breaks, WidthRange::empty(), self.generation)
    }

    /// This line with the same rows, wrapped in `generation`.
    pub(super) fn with_generation(&self, generation: u32) -> Self {
        Self {
            generation,
            ..self.clone()
        }
    }

    /// Get the bytes length of this line.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len as usize
    }

    /// Get number of soft wrapped lines of this line (include the first line).
    #[inline]
    pub(crate) fn lines_len(&self) -> usize {
        self.breaks.len() + 1
    }

    /// The byte range in the line of its row `ix`, without the line end `\n`.
    #[inline]
    pub(crate) fn row(&self, ix: usize) -> Option<Range<usize>> {
        let start = match ix.checked_sub(1) {
            Some(previous) => *self.breaks.get(previous)?,
            None => 0,
        };
        let end = self.breaks.get(ix).copied().unwrap_or(self.len);
        Some(start as usize..end as usize)
    }

    /// The byte ranges in the line of all its rows, the first one included.
    pub(crate) fn rows(&self) -> impl DoubleEndedIterator<Item = Range<usize>> {
        (0..self.lines_len()).filter_map(|ix| self.row(ix))
    }
}

/// Summary of a subtree of [`LineItem`]s, maintained incrementally by the `SumTree`.
#[derive(Debug, Clone)]
pub(crate) struct LineSummary {
    /// Number of buffer lines.
    buffer_rows: u32,
    /// Number of wrap rows (sum of each line's `lines_len()`).
    wrap_rows: u32,
    /// Byte length of the longest line in this subtree.
    max_line_len: u32,
    /// Buffer row (relative to this subtree) of the first line achieving `max_line_len`.
    longest_row: u32,
    /// Intersection permits a constant-time no-op when every line retains its current breaks.
    pub(super) valid_widths: WidthRange,
    /// Lowest generation of the lines, to find those still waiting to be wrapped.
    pub(super) min_generation: u32,
}

impl LineSummary {
    #[inline]
    pub(super) fn buffer_rows(&self) -> usize {
        self.buffer_rows as usize
    }

    #[inline]
    pub(super) fn wrap_rows(&self) -> usize {
        self.wrap_rows as usize
    }

    #[inline]
    pub(super) fn longest_row(&self) -> usize {
        self.longest_row as usize
    }
}

impl sum_tree::Summary for LineSummary {
    type Context<'a> = &'a ();

    fn zero(_: &()) -> Self {
        LineSummary {
            buffer_rows: 0,
            wrap_rows: 0,
            max_line_len: 0,
            longest_row: 0,
            valid_widths: WidthRange::all(),
            min_generation: u32::MAX,
        }
    }

    fn add_summary(&mut self, other: &Self, _: &()) {
        // Keep the leftmost row that achieves a strictly greater length
        if other.max_line_len > self.max_line_len {
            self.longest_row = self.buffer_rows.saturating_add(other.longest_row);
            self.max_line_len = other.max_line_len;
        }
        self.buffer_rows = self.buffer_rows.saturating_add(other.buffer_rows);
        self.wrap_rows = self.wrap_rows.saturating_add(other.wrap_rows);
        self.valid_widths.intersect(other.valid_widths);
        self.min_generation = self.min_generation.min(other.min_generation);
    }
}

impl sum_tree::Item for LineItem {
    type Summary = LineSummary;

    fn summary(&self, _: &()) -> LineSummary {
        LineSummary {
            buffer_rows: 1,
            wrap_rows: narrow(self.lines_len()),
            max_line_len: self.len,
            longest_row: 0,
            valid_widths: self.valid_widths,
            min_generation: self.generation,
        }
    }
}

/// A count or an offset in 32 bits. Only a line of more than 4 GiB does not fit.
fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(len: usize, breaks: &[usize]) -> Vec<Range<usize>> {
        let line = LineItem::new(len, 0, breaks, WidthRange::all(), 0);
        let rows: Vec<_> = line.rows().collect();
        assert_eq!(rows.len(), line.lines_len());
        assert_eq!(line.row(rows.len()), None);
        rows
    }

    #[test]
    fn rows_join_up_and_end_with_the_line() {
        assert_eq!(rows(0, &[]), [0..0]);
        assert_eq!(rows(5, &[]), [0..5]);
        assert_eq!(rows(9, &[4, 7]), [0..4, 4..7, 7..9]);
        // No empty row after a break at the end.
        assert_eq!(rows(7, &[4, 7]), [0..4, 4..7]);
    }

    #[test]
    fn a_line_estimate_cuts_at_characters() {
        let text = Rope::from("ab\n世界xyz");
        let line = LineItem::new(9, 3, &[], WidthRange::all(), 2);
        let estimate = |bytes| line.estimated(&text, 3, bytes);
        assert_eq!(
            estimate(4).rows().collect::<Vec<_>>(),
            [0..3, 3..7, 7..9],
            "four bytes per row"
        );
        // A character longer than a row gets one of its own.
        assert_eq!(
            estimate(1).rows().collect::<Vec<_>>(),
            [0..3, 3..6, 6..7, 7..8, 8..9]
        );
        assert_eq!((estimate(4).indent, estimate(4).generation), (0, 2));
        assert_eq!(estimate(usize::MAX).lines_len(), 1);
    }

    #[test]
    fn a_line_stays_small() {
        // One of each per line of an open file.
        assert!(size_of::<LineItem>() + size_of::<LineSummary>() <= 68);
    }
}
