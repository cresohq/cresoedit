//! The active cell, the selected block, and which rows are shown (all of them, or a filter's
//! result). Positions are (index into the shown rows, column). Free of GPUI.

use std::ops::Range;
use std::sync::Arc;

/// A cell position: (index into the shown rows, column).
pub(super) type Cell = (usize, usize);

/// How a key moves the active cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Motion {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    RowStart,
    RowEnd,
    Start,
    End,
}

/// The active cell and, while a block is selected, the cell where the selection started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Selection {
    pub(super) active: Cell,
    pub(super) anchor: Option<Cell>,
}

impl Selection {
    /// Moves the active cell in a grid of `rows` × `columns` (`page` rows per page).
    /// `extend` keeps the anchor (or starts one at the old active cell).
    pub(super) fn apply(
        &mut self,
        motion: Motion,
        extend: bool,
        rows: usize,
        columns: usize,
        page: usize,
    ) {
        let (row, column) = self.active;
        let last_row = rows.saturating_sub(1);
        let last_column = columns.saturating_sub(1);
        let next = match motion {
            Motion::Left => (row, column.saturating_sub(1)),
            Motion::Right => (row, (column + 1).min(last_column)),
            Motion::Up => (row.saturating_sub(1), column),
            Motion::Down => ((row + 1).min(last_row), column),
            Motion::PageUp => (row.saturating_sub(page.max(1)), column),
            Motion::PageDown => ((row + page.max(1)).min(last_row), column),
            Motion::RowStart => (row, 0),
            Motion::RowEnd => (row, last_column),
            Motion::Start => (0, column),
            Motion::End => (last_row, column),
        };
        self.move_to(next, extend);
    }

    /// Makes `cell` active; `extend` selects the block from the anchor to it.
    pub(super) fn move_to(&mut self, cell: Cell, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.active);
        } else {
            self.anchor = None;
        }
        self.active = cell;
    }

    /// Selects every cell of a `rows` × `columns` grid.
    pub(super) const fn select_all(&mut self, rows: usize, columns: usize) {
        self.anchor = Some((0, 0));
        self.active = (rows.saturating_sub(1), columns.saturating_sub(1));
    }

    /// The selected rows and columns (just the active cell without a block).
    pub(super) fn block(&self) -> (Range<usize>, Range<usize>) {
        let (row, column) = self.active;
        let (anchor_row, anchor_column) = self.anchor.unwrap_or(self.active);
        (
            row.min(anchor_row)..row.max(anchor_row) + 1,
            column.min(anchor_column)..column.max(anchor_column) + 1,
        )
    }

    pub(super) fn contains(&self, cell: Cell) -> bool {
        let (rows, columns) = self.block();
        rows.contains(&cell.0) && columns.contains(&cell.1)
    }

    /// Keeps the selection inside a grid of `rows` × `columns`.
    pub(super) fn clamp(&mut self, rows: usize, columns: usize) {
        let last = (rows.saturating_sub(1), columns.saturating_sub(1));
        self.active = clamp_cell(self.active, last);
        self.anchor = self.anchor.map(|anchor| clamp_cell(anchor, last));
    }
}

/// `cell` moved inside the grid whose last cell is `last`.
fn clamp_cell((row, column): Cell, last: Cell) -> Cell {
    (row.min(last.0), column.min(last.1))
}

/// The records shown, in order: every record from `first` on, or a filter's matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ShownRows {
    All { first: usize, count: usize },
    Filtered(Arc<[usize]>),
}

impl Default for ShownRows {
    fn default() -> Self {
        Self::All { first: 0, count: 0 }
    }
}

impl ShownRows {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::All { count, .. } => *count,
            Self::Filtered(rows) => rows.len(),
        }
    }

    /// The record shown at `index`.
    pub(super) fn record(&self, index: usize) -> Option<usize> {
        match self {
            Self::All { first, count } => (index < *count).then(|| first + index),
            Self::Filtered(rows) => rows.get(index).copied(),
        }
    }

    /// Where `record` is shown, if it is.
    pub(super) fn index_of(&self, record: usize) -> Option<usize> {
        match self {
            Self::All { first, count } => record.checked_sub(*first).filter(|index| index < count),
            Self::Filtered(rows) => rows.binary_search(&record).ok(),
        }
    }

    /// The records shown at the indices in `range`.
    pub(super) fn records(&self, range: Range<usize>) -> Vec<usize> {
        range.filter_map(|index| self.record(index)).collect()
    }

    pub(super) const fn is_filtered(&self) -> bool {
        matches!(self, Self::Filtered(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motions_stay_inside_the_grid() {
        let mut selection = Selection::default();
        selection.apply(Motion::Left, false, 10, 4, 3);
        assert_eq!(selection.active, (0, 0));
        selection.apply(Motion::PageDown, false, 10, 4, 3);
        assert_eq!(selection.active, (3, 0));
        selection.apply(Motion::RowEnd, false, 10, 4, 3);
        assert_eq!(selection.active, (3, 3));
        selection.apply(Motion::Right, false, 10, 4, 3);
        assert_eq!(selection.active, (3, 3));
        selection.apply(Motion::End, false, 10, 4, 3);
        assert_eq!(selection.active, (9, 3));
        selection.apply(Motion::Down, false, 10, 4, 3);
        assert_eq!(selection.active, (9, 3));
        selection.apply(Motion::Start, false, 10, 4, 3);
        assert_eq!(selection.active, (0, 3));
    }

    #[test]
    fn extending_selects_a_block_from_the_anchor() {
        let mut selection = Selection::default();
        selection.move_to((2, 1), false);
        selection.apply(Motion::Up, true, 10, 4, 3);
        selection.apply(Motion::Right, true, 10, 4, 3);
        assert_eq!(selection.block(), (1..3, 1..3));
        assert!(selection.contains((2, 2)) && !selection.contains((0, 1)));
        selection.apply(Motion::Down, false, 10, 4, 3);
        assert_eq!(selection.anchor, None);
        selection.select_all(5, 2);
        assert_eq!(selection.block(), (0..5, 0..2));
        selection.clamp(3, 1);
        assert_eq!(selection.block(), (0..3, 0..1));
    }

    #[test]
    fn shown_rows_map_both_ways() {
        let all = ShownRows::All { first: 1, count: 3 };
        assert_eq!(all.record(0), Some(1));
        assert_eq!(all.record(3), None);
        assert_eq!(all.index_of(3), Some(2));
        assert_eq!(all.index_of(0), None);
        let filtered = ShownRows::Filtered(Arc::from([2, 5, 9]));
        assert_eq!(filtered.len(), 3);
        assert_eq!(filtered.record(1), Some(5));
        assert_eq!(filtered.index_of(9), Some(2));
        assert_eq!(filtered.index_of(4), None);
        assert_eq!(filtered.records(1..5), [5, 9]);
    }
}
