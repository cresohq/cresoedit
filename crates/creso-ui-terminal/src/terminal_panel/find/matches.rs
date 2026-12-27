//! The matches of the terminal find bar and the current one, without GPUI.

use creso_terminal::{TerminalMatch, TextPos};

/// Columns `[start, end)` of one match on one row, and whether it is the current match.
pub(in crate::terminal_panel) type RowHit = (usize, usize, bool);

/// Matches of the last finished search in one terminal tab.
#[derive(Debug, Default)]
pub(super) struct FindMatches {
    matches: Vec<TerminalMatch>,
    current: Option<usize>,
    /// Tab the matches belong to.
    tab_id: Option<u64>,
    /// Session revision of the text that was searched.
    revision: u64,
}

impl FindMatches {
    /// Forgets every match (empty query).
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether the matches were found in `tab_id` at `revision`.
    pub(super) fn is_current(&self, tab_id: u64, revision: u64) -> bool {
        self.tab_id == Some(tab_id) && self.revision == revision
    }

    /// Whether the matches belong to `tab_id`.
    pub(super) fn is_for_tab(&self, tab_id: u64) -> bool {
        self.tab_id == Some(tab_id)
    }

    /// Takes the results of a new search.
    ///
    /// For a new query (`pick_near = Some(bottom row of the viewport)`), the current match is
    /// the last one that starts at or above that row, else the first. For a refresh after new
    /// output in the same tab (`None`), the current match stays where it was when it still
    /// exists, else moves to the next one after it.
    pub(super) fn replace(
        &mut self,
        tab_id: u64,
        revision: u64,
        matches: Vec<TerminalMatch>,
        pick_near: Option<usize>,
    ) {
        let previous = (self.tab_id == Some(tab_id))
            .then(|| self.current_match().map(|hit| hit.start))
            .flatten();
        self.current = match (pick_near, previous) {
            (Some(bottom), _) => last_at_or_above(&matches, bottom),
            (None, Some(start)) => at_or_after(&matches, start),
            (None, None) => last_at_or_above(&matches, usize::MAX),
        };
        self.matches = matches;
        self.tab_id = Some(tab_id);
        self.revision = revision;
    }

    pub(super) fn current_match(&self) -> Option<&TerminalMatch> {
        self.matches.get(self.current?)
    }

    pub(super) const fn has_matches(&self) -> bool {
        !self.matches.is_empty()
    }

    /// Moves to the next (`forward`) or previous match, wrapping around; returns it.
    pub(super) fn step(&mut self, forward: bool) -> Option<&TerminalMatch> {
        let count = self.matches.len();
        if count == 0 {
            return None;
        }
        self.current = Some(match (self.current, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
        });
        self.current_match()
    }

    /// Status label: `3 of 12`, `No results`, or empty before the first search.
    pub(super) fn label(&self, query_is_empty: bool) -> String {
        if query_is_empty || self.tab_id.is_none() {
            return String::new();
        }
        match (self.current, self.matches.len()) {
            (_, 0) => tr!("terminal.matches.no_results").to_owned(),
            (Some(index), count) => tr!("terminal.matches.of", index = index + 1, count),
            (None, count) => count.to_string(),
        }
    }

    /// The parts of matches on text row `row`, left to right.
    pub(in crate::terminal_panel) fn hits_on_row(&self, row: usize) -> Vec<RowHit> {
        // Matches are ordered and disjoint, so their end rows are sorted too.
        let first = self.matches.partition_point(|hit| hit.end.row < row);
        self.matches
            .get(first..)
            .unwrap_or_default()
            .iter()
            .enumerate()
            .take_while(|(_, hit)| hit.start.row <= row)
            .filter_map(|(offset, hit)| {
                let (start, end) = hit.columns_on_row(row)?;
                Some((start, end, self.current == Some(first + offset)))
            })
            .collect()
    }
}

/// Index of the last match starting on or above `row`, else of the first match.
fn last_at_or_above(matches: &[TerminalMatch], row: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(
        matches
            .partition_point(|hit| hit.start.row <= row)
            .saturating_sub(1),
    )
}

/// Index of the first match starting at or after `start`, else of the last match.
fn at_or_after(matches: &[TerminalMatch], start: TextPos) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let index = matches.partition_point(|hit| hit.start < start);
    Some(index.min(matches.len() - 1))
}

#[cfg(test)]
mod tests;
