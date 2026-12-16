//! The panel's state without GPUI: which rows are cached, which pages to fetch and how keys
//! move the cursor.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use creso_extensions::ui::panel::Row;

/// Rows fetched in one request.
pub(super) const PAGE: usize = 50;
/// Pages kept in memory; the ones farthest from the visible rows go first.
const MAX_PAGES: usize = 24;

#[derive(Debug)]
struct Page {
    revision: u64,
    rows: Arc<[Row]>,
}

/// Rows received from the extension, by page. A new revision keeps the old rows on screen until
/// their pages arrive again.
#[derive(Debug, Default)]
pub(super) struct PageCache {
    revision: u64,
    total: usize,
    pages: HashMap<usize, Page>,
    requested: HashSet<usize>,
}

impl PageCache {
    pub(super) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) const fn total(&self) -> usize {
        self.total
    }

    pub(super) const fn set_total(&mut self, total: usize) {
        self.total = total;
    }

    /// Whether a page is on its way.
    pub(super) fn loading(&self) -> bool {
        !self.requested.is_empty()
    }

    /// The row at `index`, current or from the revision before, when its page arrived.
    pub(super) fn row(&self, index: usize) -> Option<&Row> {
        self.pages.get(&(index / PAGE))?.rows.get(index % PAGE)
    }

    /// The rows may have changed: refetch them, and show the cached ones until then.
    pub(super) fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.requested.clear();
    }

    /// The rows belong to another query: drop them.
    pub(super) fn reset(&mut self, total: usize) {
        self.invalidate();
        self.pages.clear();
        self.total = total;
    }

    /// Pages to fetch so `visible` and one page on each side are current. Marks them requested.
    pub(super) fn missing(&mut self, visible: Range<usize>) -> Vec<usize> {
        if self.total == 0 {
            return Vec::new();
        }
        let last_page = (self.total - 1) / PAGE;
        let first = (visible.start / PAGE).saturating_sub(1).min(last_page);
        let last = (visible.end.saturating_sub(1) / PAGE + 1).min(last_page);
        let wanted: Vec<usize> = (first..=last)
            .filter(|page| {
                let fresh = self
                    .pages
                    .get(page)
                    .is_some_and(|cached| cached.revision == self.revision);
                !fresh && !self.requested.contains(page)
            })
            .collect();
        self.requested.extend(wanted.iter().copied());
        self.evict(usize::midpoint(first, last));
        wanted
    }

    /// Stores page `page` fetched at `revision`; `total` is the answer's row count. Returns
    /// `false` for an answer to an older revision.
    pub(super) fn insert(
        &mut self,
        page: usize,
        revision: u64,
        rows: Vec<Row>,
        total: usize,
    ) -> bool {
        if revision != self.revision {
            return false;
        }
        self.requested.remove(&page);
        self.total = total;
        self.pages.insert(
            page,
            Page {
                revision,
                rows: rows.into(),
            },
        );
        true
    }

    /// A fetch of `page` failed; it may be asked for again.
    pub(super) fn failed(&mut self, page: usize, revision: u64) {
        if revision == self.revision {
            self.requested.remove(&page);
        }
    }

    fn evict(&mut self, center: usize) {
        while self.pages.len() > MAX_PAGES {
            let Some(farthest) = self
                .pages
                .keys()
                .copied()
                .max_by_key(|page| page.abs_diff(center))
            else {
                return;
            };
            self.pages.remove(&farthest);
        }
    }
}

/// The cursor after moving `delta` rows within `total` rows. Starts at the first row.
pub(super) fn move_cursor(cursor: Option<usize>, delta: isize, total: usize) -> Option<usize> {
    let last = total.checked_sub(1)?;
    Some(cursor.map_or(0, |current| current.saturating_add_signed(delta).min(last)))
}

#[cfg(test)]
mod tests;
