//! Which characters of a row are highlighted: the cursor, the selection, and the search match.

use std::ops::Range;

use creso_core::hex::{HexCursor, HexPane, RowLayout};

/// A highlight on some characters of a row, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Mark {
    /// The digit or character the next keystroke writes.
    Cursor,
    /// The same byte in the other pane, or the other digit of the byte.
    CursorEcho,
    /// Selected bytes.
    Selection,
    /// The current search match.
    Match,
}

/// The cursor, selection, and match of the view, for marking rows.
#[derive(Debug, Clone)]
pub(super) struct Marks {
    pub(super) cursor: HexCursor,
    pub(super) selection: Option<Range<u64>>,
    pub(super) found: Option<Range<u64>>,
}

impl Marks {
    /// Highlight runs of the row whose first byte is `row_start`, in character ranges of the
    /// row text, sorted and without overlaps.
    pub(super) fn row(&self, layout: RowLayout, row_start: u64) -> Vec<(Range<usize>, Mark)> {
        let mut columns: Vec<Option<Mark>> = vec![None; layout.width()];
        let mut set = |range: Range<usize>, mark: Mark| {
            for slot in columns.iter_mut().take(range.end).skip(range.start) {
                if slot.is_none_or(|current| mark < current) {
                    *slot = Some(mark);
                }
            }
        };
        for (range, mark) in [
            (&self.found, Mark::Match),
            (&self.selection, Mark::Selection),
        ] {
            let Some(range) = range else { continue };
            for index in 0..16_usize {
                let offset = row_start + index as u64;
                if !range.contains(&offset) {
                    continue;
                }
                let joins_next = index != 7 && index != 15 && range.contains(&(offset + 1));
                let hex = layout.hex_col(index);
                set(hex..hex + 2 + usize::from(joins_next), mark);
                let text = layout.text_col(index);
                set(text..text + 1, mark);
            }
        }
        let cursor = self.cursor;
        if let Some(index) = cursor
            .offset
            .checked_sub(row_start)
            .filter(|index| *index < 16)
            .and_then(|index| usize::try_from(index).ok())
        {
            let hex = layout.hex_col(index);
            let text = layout.text_col(index);
            match cursor.pane {
                HexPane::Hex => {
                    let typed = hex + usize::from(cursor.low_nibble);
                    set(hex..hex + 2, Mark::CursorEcho);
                    set(typed..typed + 1, Mark::Cursor);
                    set(text..text + 1, Mark::CursorEcho);
                }
                HexPane::Text => {
                    set(hex..hex + 2, Mark::CursorEcho);
                    set(text..text + 1, Mark::Cursor);
                }
            }
        }
        runs(&columns)
    }
}

/// Joins equal neighbouring columns into ranges.
fn runs(columns: &[Option<Mark>]) -> Vec<(Range<usize>, Mark)> {
    let mut out: Vec<(Range<usize>, Mark)> = Vec::new();
    for (column, mark) in columns.iter().enumerate() {
        let Some(mark) = *mark else { continue };
        match out.last_mut() {
            Some((range, last)) if *last == mark && range.end == column => range.end += 1,
            _ => out.push((column..column + 1, mark)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(offset: u64, pane: HexPane, low: bool) -> Marks {
        Marks {
            cursor: HexCursor {
                offset,
                pane,
                low_nibble: low,
                anchor: None,
            },
            selection: None,
            found: None,
        }
    }

    #[test]
    fn the_cursor_marks_the_digit_to_type_and_echoes_the_other_pane() {
        let layout = RowLayout::for_len(64);
        let hex = layout.hex_col(2);
        let text = layout.text_col(2);
        let row = marks(18, HexPane::Hex, true).row(layout, 16);
        assert_eq!(
            row,
            [
                (hex..hex + 1, Mark::CursorEcho),
                (hex + 1..hex + 2, Mark::Cursor),
                (text..text + 1, Mark::CursorEcho),
            ]
        );
        let row = marks(18, HexPane::Text, false).row(layout, 16);
        assert_eq!(
            row,
            [
                (hex..hex + 2, Mark::CursorEcho),
                (text..text + 1, Mark::Cursor)
            ]
        );
        assert_eq!(marks(40, HexPane::Hex, false).row(layout, 16).len(), 0);
    }

    #[test]
    fn selections_join_neighbours_and_the_cursor_wins() {
        let layout = RowLayout::for_len(64);
        let mut state = marks(1, HexPane::Hex, false);
        state.selection = Some(0..3);
        state.found = Some(2..5);
        let row = state.row(layout, 0);
        let first = layout.hex_col(0);
        assert_eq!(row.first(), Some(&(first..first + 3, Mark::Selection)));
        assert!(row.iter().any(|(_, mark)| *mark == Mark::Cursor));
        assert!(row.iter().any(|(_, mark)| *mark == Mark::Match));
        // Runs are sorted and do not overlap.
        assert!(row.windows(2).all(|pair| match pair {
            [(a, _), (b, _)] => a.end <= b.start,
            _ => true,
        }));
    }
}
