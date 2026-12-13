//! Markers streamed in by a TODO Explorer scan, and what the Quick Open list says about them.
//! Pure state: testable without GPUI.

use creso_projects::{MarkerHit, MarkerQuery, MarkerSet};

/// Most markers kept from one scan.
pub(crate) const MAX_MARKERS: usize = 2_000;
/// Most markers shown in the Quick Open list at once.
pub(crate) const MARKER_LIST_LIMIT: usize = 100;

/// The markers of one scan, sorted by path and line.
#[derive(Debug, Default)]
pub(crate) struct MarkerResults {
    hits: Vec<MarkerHit>,
    finished: bool,
    truncated: bool,
}

/// The markers to show for a filter.
#[derive(Debug)]
pub(crate) struct MarkerMatches<'a> {
    pub(crate) shown: Vec<&'a MarkerHit>,
    /// How many markers pass the filter in total.
    pub(crate) total: usize,
}

impl MarkerResults {
    /// Adds the markers of one or more files and keeps the list sorted.
    pub(crate) fn append(&mut self, batch: Vec<MarkerHit>) {
        if batch.is_empty() {
            return;
        }
        let room = MAX_MARKERS.saturating_sub(self.hits.len());
        if batch.len() > room {
            self.truncated = true;
        }
        self.hits.extend(batch.into_iter().take(room));
        // Stable and run-aware: the sorted prefix plus a few sorted files merge in near-linear time.
        self.hits.sort_by(|a, b| {
            a.relative_path
                .cmp(&b.relative_path)
                .then(a.line_number.cmp(&b.line_number))
        });
    }

    /// Marks the scan as done.
    pub(crate) const fn finish(&mut self, truncated: bool) {
        self.finished = true;
        self.truncated |= truncated;
    }

    #[cfg(test)]
    pub(crate) const fn is_finished(&self) -> bool {
        self.finished
    }

    #[cfg(test)]
    pub(crate) const fn len(&self) -> usize {
        self.hits.len()
    }

    /// The markers that pass `query`, at most [`MARKER_LIST_LIMIT`] of them.
    pub(crate) fn matches(&self, query: &MarkerQuery) -> MarkerMatches<'_> {
        let mut shown = Vec::new();
        let mut total = 0;
        for hit in self.hits.iter().filter(|hit| query.matches(hit)) {
            total += 1;
            if shown.len() < MARKER_LIST_LIMIT {
                shown.push(hit);
            }
        }
        MarkerMatches { shown, total }
    }

    /// The line shown instead of an empty list.
    pub(crate) fn empty_note(&self, markers: &MarkerSet) -> String {
        let names = marker_names(markers);
        if !self.finished {
            format!("Searching the project for {names}…")
        } else if self.hits.is_empty() {
            format!("No {names} markers in this project.")
        } else {
            String::from("No markers match this filter.")
        }
    }

    /// The line shown under a non-empty list, if any.
    pub(crate) fn footer_note(&self, shown: usize, total: usize) -> Option<String> {
        let mut parts = Vec::new();
        if total > shown {
            parts.push(format!(
                "Showing {shown} of {total} markers. Type to narrow the list."
            ));
        }
        if !self.finished {
            parts.push(String::from("Still searching…"));
        } else if self.truncated {
            parts.push(format!(
                "Only the first {MAX_MARKERS} markers of the project are listed."
            ));
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

/// `TODO, FIXME, or HACK`.
fn marker_names(markers: &MarkerSet) -> String {
    match markers.words() {
        [] => String::from("marker"),
        [one] => one.to_string(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => {
            let head: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
            format!("{}, or {last}", head.join(", "))
        }
    }
}

#[cfg(test)]
mod tests;
