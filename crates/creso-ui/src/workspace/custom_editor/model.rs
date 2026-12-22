//! The custom editor tab's state without GPUI: which rows are cached, which to fetch, and how
//! keys move the cursor.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use creso_extensions::editors::{Cell, Changed, Effect, Layout, Row, Selection};

/// A toolbar or status change alone must preserve cached rows. After an external
/// rewrite, a confirmation may be the last chance to inspect those bytes.
pub(super) fn changed_rows(current: &Layout, effect: &Effect) -> Changed {
    if effect.layout.as_ref().is_some_and(|next| {
        next.rows != current.rows
            || next.columns != current.columns
            || next.row_header_width != current.row_header_width
    }) {
        Changed::All
    } else {
        effect.changed
    }
}

/// Rows fetched in one request.
pub(super) const PAGE: u64 = 64;
/// Pages kept in memory; the ones farthest from the visible rows go first.
const MAX_PAGES: usize = 48;
/// Separate row ranges refetched after a small change; more drop their pages instead.
const MAX_PATCH_RUNS: usize = 4;

/// Rows received from the extension, by page, for one content revision.
#[derive(Debug, Default)]
pub(super) struct RowCache {
    /// Bumped whenever cached rows become stale; answers for an older revision are dropped.
    revision: u64,
    pages: HashMap<u64, Arc<[Row]>>,
    requested: HashSet<u64>,
    /// Cached rows that changed and wait for their refetch at the current revision.
    stale: BTreeSet<u64>,
}

impl RowCache {
    /// Editing needs the current content, even when a refetch still paints the old row.
    pub(super) fn current(&self, index: u64) -> bool {
        !self.stale.contains(&index) && self.row(index).is_some()
    }

    pub(super) const fn revision(&self) -> u64 {
        self.revision
    }

    /// The row at `index`, when its page arrived.
    pub(super) fn row(&self, index: u64) -> Option<&Row> {
        let page = self.pages.get(&(index / PAGE))?;
        page.get(usize::try_from(index % PAGE).ok()?)
    }

    /// Pages to fetch so `visible` and one page around it are cached. Marks them requested.
    pub(super) fn missing(&mut self, visible: Range<u64>, total: u64) -> Vec<u64> {
        if total == 0 {
            return Vec::new();
        }
        let first = (visible.start / PAGE).saturating_sub(1);
        let last_row = visible.end.min(total).saturating_sub(1);
        let last = (last_row / PAGE + 1).min((total - 1) / PAGE);
        let wanted: Vec<u64> = (first..=last)
            .filter(|page| !self.pages.contains_key(page) && !self.requested.contains(page))
            .collect();
        self.requested.extend(wanted.iter().copied());
        self.evict(first, last);
        wanted
    }

    /// Stores page `page` fetched at `revision`. Returns `false` for a stale answer.
    pub(super) fn insert(&mut self, page: u64, revision: u64, rows: Vec<Row>) -> bool {
        if revision != self.revision {
            return false;
        }
        self.requested.remove(&page);
        // Asked for after the change, so these rows are current.
        let first = page * PAGE;
        self.stale
            .retain(|row| !(first..first.saturating_add(PAGE)).contains(row));
        self.pages.insert(page, rows.into());
        true
    }

    /// Replaces cached rows from `start` with `rows` fetched at `revision`. Returns `false` for
    /// a stale answer.
    pub(super) fn patch(&mut self, start: u64, revision: u64, rows: Vec<Row>) -> bool {
        if revision != self.revision {
            return false;
        }
        for (index, row) in (start..).zip(rows) {
            self.stale.remove(&index);
            let Some(page) = self.pages.get_mut(&(index / PAGE)) else {
                continue;
            };
            if let Some(slot) = usize::try_from(index % PAGE)
                .ok()
                .and_then(|slot| Arc::make_mut(page).get_mut(slot))
            {
                *slot = row;
            }
        }
        true
    }

    /// A fetch of `page` at `revision` failed; it may be requested again.
    pub(super) fn failed(&mut self, page: u64, revision: u64) {
        if revision == self.revision {
            self.requested.remove(&page);
        }
    }

    /// Applies a change: a few changed rows are kept and refetched alone (the returned ranges),
    /// larger changes drop their pages, which [`Self::missing`] then asks for again. Every
    /// change bumps the revision, so answers asked for before it are dropped; rows still
    /// waiting for an earlier refetch are asked for again with this one.
    pub(super) fn invalidate(&mut self, changed: Changed) -> Vec<Range<u64>> {
        match changed {
            Changed::Nothing => return Vec::new(),
            Changed::Rows { start, count } => {
                let end = start.saturating_add(count.max(1));
                if count <= PAGE {
                    let cached: Vec<u64> = (start..end)
                        .filter(|row| self.pages.contains_key(&(row / PAGE)))
                        .collect();
                    self.stale.extend(cached);
                } else {
                    let (first, last) = (start / PAGE, (end - 1) / PAGE);
                    self.pages.retain(|page, _| *page < first || *page > last);
                    self.stale.retain(|row| !(start..end).contains(row));
                }
            }
            // Everything, and changes of newer SDK versions.
            _ => {
                self.pages.clear();
                self.stale.clear();
            }
        }
        // Answers on their way may hold old rows of any page.
        self.requested.clear();
        self.revision = self.revision.wrapping_add(1);
        let runs = runs(&self.stale);
        if runs.len() > MAX_PATCH_RUNS {
            // Scattered changes: fetching whole pages again is simpler.
            let pages: HashSet<u64> = self.stale.iter().map(|row| row / PAGE).collect();
            self.pages.retain(|page, _| !pages.contains(page));
            self.stale.clear();
            return Vec::new();
        }
        runs
    }

    /// Keeps at most [`MAX_PAGES`], dropping the ones farthest from `first..=last`.
    fn evict(&mut self, first: u64, last: u64) {
        if self.pages.len() <= MAX_PAGES {
            return;
        }
        let distance = |page: u64| first.saturating_sub(page).max(page.saturating_sub(last));
        let mut pages: Vec<u64> = self.pages.keys().copied().collect();
        pages.sort_by_key(|page| std::cmp::Reverse(distance(*page)));
        let excess = self.pages.len() - MAX_PAGES;
        for page in pages.into_iter().take(excess) {
            self.pages.remove(&page);
        }
    }
}

/// Consecutive rows of `rows` as ranges of at most [`PAGE`] rows.
fn runs(rows: &BTreeSet<u64>) -> Vec<Range<u64>> {
    let mut runs: Vec<Range<u64>> = Vec::new();
    for &row in rows {
        match runs.last_mut() {
            Some(run) if run.end == row && run.end - run.start < PAGE => run.end = row + 1,
            _ => runs.push(row..row + 1),
        }
    }
    runs
}

/// Keys the host handles itself unless the extension moves its own cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Move {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    /// Start of the row; with `document`, start of the document.
    Home {
        document: bool,
    },
    /// End of the row; with `document`, end of the document.
    End {
        document: bool,
    },
}

impl Move {
    /// The move for a key name, or `None` for keys the extension handles.
    pub(super) fn from_key(key: &str, control_or_platform: bool) -> Option<Self> {
        Some(match key {
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            "pageup" => Self::PageUp,
            "pagedown" => Self::PageDown,
            "home" => Self::Home {
                document: control_or_platform,
            },
            "end" => Self::End {
                document: control_or_platform,
            },
            _ => return None,
        })
    }
}

/// Moves the cursor in a grid of `rows` × `columns`; `page` is the number of visible rows.
/// With `extend`, the selection grows from where it started.
pub(super) fn navigate(
    selection: Selection,
    movement: Move,
    extend: bool,
    rows: u64,
    columns: u16,
    page: u64,
) -> Selection {
    let Cell { row, column } = selection.cursor;
    let last_row = rows.saturating_sub(1);
    let last_column = columns.saturating_sub(1);
    let page = page.max(1);
    let cursor = match movement {
        Move::Left => Cell {
            row,
            column: column.saturating_sub(1),
        },
        Move::Right => Cell {
            row,
            column: (column + 1).min(last_column),
        },
        Move::Up => Cell {
            row: row.saturating_sub(1),
            column,
        },
        Move::Down => Cell {
            row: (row + 1).min(last_row),
            column,
        },
        Move::PageUp => Cell {
            row: row.saturating_sub(page),
            column,
        },
        Move::PageDown => Cell {
            row: row.saturating_add(page).min(last_row),
            column,
        },
        Move::Home { document } => Cell {
            row: if document { 0 } else { row },
            column: 0,
        },
        Move::End { document } => Cell {
            row: if document { last_row } else { row },
            column: last_column,
        },
    };
    let moved = Selection::new(cursor);
    if extend {
        moved.with_anchor(selection.anchor.unwrap_or(selection.cursor))
    } else {
        moved
    }
}

/// Whether `cell` lies in the rectangle between the selection's anchor and cursor.
pub(super) fn selected(selection: &Selection, cell: Cell) -> bool {
    let Some(anchor) = selection.anchor else {
        return false;
    };
    let (top, bottom) = ordered(anchor.row, selection.cursor.row);
    let (left, right) = ordered(anchor.column, selection.cursor.column);
    (top..=bottom).contains(&cell.row) && (left..=right).contains(&cell.column)
}

fn ordered<T: Ord>(a: T, b: T) -> (T, T) {
    if a <= b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests;
