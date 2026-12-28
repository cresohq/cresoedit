//! Markers streamed in by a TODO Explorer scan, and what the Quick Open list says about them.
//! Pure state: testable without GPUI.

use creso_projects::{MarkerHit, MarkerQuery, MarkerSearchSummary, MarkerSet};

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
    /// Files and folders the scan could not read.
    unreadable: usize,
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
    pub(crate) const fn finish(&mut self, summary: &MarkerSearchSummary) {
        self.finished = true;
        self.truncated |= summary.truncated;
        self.unreadable = summary.unreadable;
    }

    /// Says that markers can be missing because files could not be read.
    fn unreadable_note(&self) -> Option<String> {
        (self.unreadable > 0).then(|| tr_n!("app.results.could_not_be_read", self.unreadable))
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
        let note = if !self.finished {
            tr!("app.results.searching_the_project_for", names)
        } else if self.hits.is_empty() {
            tr!("app.results.no_markers_in_this_project", names)
        } else {
            String::from(tr!("app.results.no_markers_match_this_filter"))
        };
        match self.unreadable_note() {
            Some(unreadable) => format!("{note} {unreadable}"),
            None => note,
        }
    }

    /// The line shown under a non-empty list, if any.
    pub(crate) fn footer_note(&self, shown: usize, total: usize) -> Option<String> {
        let mut parts = Vec::new();
        if total > shown {
            parts.push(tr!(
                "app.results.showing_of_markers_type_to_narrow",
                shown,
                total
            ));
        }
        if !self.finished {
            parts.push(String::from(tr!("app.results.still_searching")));
        } else if self.truncated {
            parts.push(tr!(
                "app.results.only_the_first_markers_of_the",
                max_markers = MAX_MARKERS
            ));
        }
        parts.extend(self.unreadable_note());
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

/// `TODO, FIXME, or HACK`.
fn marker_names(markers: &MarkerSet) -> String {
    match markers.words() {
        [] => String::from(tr!("app.results.marker")),
        [one] => one.to_string(),
        [first, second] => tr!("app.results.or_2", first, second),
        [rest @ .., last] => {
            let head: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
            tr!("app.results.or", head = head.join(", "), last)
        }
    }
}

#[cfg(test)]
mod tests;
