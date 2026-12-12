//! Placeholder session after a snippet was inserted: stop navigation and
//! tracking of the stop ranges while the user edits.
//!
//! All offsets are byte offsets into the document. The session never reads the
//! document; the editor reports every edit through [`SnippetSession::apply_edit`]
//! and asks for the ranges to select through [`SnippetSession::next_stop`] and
//! [`SnippetSession::previous_stop`].

use std::ops::Range;

use super::body::ExpandedSnippet;

/// Ranges to select after a stop change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopMove {
    /// Select these ranges; the session continues.
    Select(Vec<Range<usize>>),
    /// Select these ranges (the final `$0` stop); the session is over.
    Finish(Vec<Range<usize>>),
}

/// Selections to set right after inserting a snippet, and the session that
/// follows them (if the snippet has any placeholder before `$0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetStart {
    /// Ranges to select once the text is inserted.
    pub selections: Vec<Range<usize>>,
    /// Placeholder session; `None` when the snippet only has `$0`.
    pub session: Option<SnippetSession>,
}

/// One edit as reported by the editor: `start..old_end` was replaced by
/// `start..new_end` (coordinates of the document right before the edit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnippetEdit {
    /// First changed byte.
    pub start: usize,
    /// End of the replaced text before the edit.
    pub old_end: usize,
    /// End of the inserted text after the edit.
    pub new_end: usize,
}

/// Active placeholder session of one editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetSession {
    /// Stop ranges in visiting order; the last entry is `$0`.
    stops: Vec<Vec<Range<usize>>>,
    /// Range covered by the inserted snippet.
    bounds: Range<usize>,
    /// Index into `stops` of the active stop.
    current: usize,
    /// The insertion edit itself, which the editor reports after the session
    /// was created. The ranges above already describe the text after it.
    pending_insert: Option<SnippetEdit>,
}

impl SnippetSession {
    /// Builds the selections and session for inserting `expanded` in place of
    /// `replaced` (the typed prefix).
    #[must_use]
    pub fn start(replaced: Range<usize>, expanded: &ExpandedSnippet) -> SnippetStart {
        let base = replaced.start;
        let stops: Vec<Vec<Range<usize>>> = expanded
            .tab_stops
            .iter()
            .map(|stop| {
                stop.ranges
                    .iter()
                    .map(|range| base + range.start..base + range.end)
                    .collect()
            })
            .filter(|ranges: &Vec<Range<usize>>| !ranges.is_empty())
            .collect();
        let text_end = base + expanded.text.len();
        let selections = stops
            .first()
            .cloned()
            .unwrap_or_else(|| std::iter::once(text_end..text_end).collect());
        if stops.len() < 2 {
            return SnippetStart {
                selections,
                session: None,
            };
        }
        SnippetStart {
            selections,
            session: Some(Self {
                stops,
                bounds: base..text_end,
                current: 0,
                pending_insert: Some(SnippetEdit {
                    start: base,
                    old_end: replaced.end,
                    new_end: text_end,
                }),
            }),
        }
    }

    /// Range covered by the inserted snippet (grows and shrinks with edits).
    #[must_use]
    pub fn bounds(&self) -> Range<usize> {
        self.bounds.clone()
    }

    /// Index of the active stop in visiting order (`0` is the first placeholder).
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn current_index(&self) -> usize {
        self.current
    }

    /// Current ranges of the active stop.
    #[must_use]
    pub fn current_ranges(&self) -> &[Range<usize>] {
        self.stops.get(self.current).map_or(&[], Vec::as_slice)
    }

    /// Whether the session still waits for its own insertion edit.
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.pending_insert.is_some()
    }

    /// Updates all ranges for one edit. Returns `false` when the session must
    /// end: the first edit was not the insertion, or the edit crosses the
    /// snippet bounds.
    pub fn apply_edit(&mut self, edit: SnippetEdit) -> bool {
        if let Some(expected) = self.pending_insert.take() {
            return expected == edit;
        }
        let SnippetEdit { start, old_end, .. } = edit;
        if old_end < start {
            return false;
        }
        let crosses_start = start < self.bounds.start && old_end > self.bounds.start;
        let crosses_end = start < self.bounds.end && old_end > self.bounds.end;
        if crosses_start || crosses_end {
            return false;
        }
        self.bounds = map_inclusive(&self.bounds, edit);
        let current = self.current;
        for (index, ranges) in self.stops.iter_mut().enumerate() {
            for range in ranges.iter_mut() {
                *range = if index == current {
                    map_inclusive(range, edit)
                } else {
                    map_exclusive(range, edit)
                };
            }
        }
        true
    }

    /// Moves to the next stop. Reaching `$0` finishes the session.
    pub fn next_stop(&mut self) -> StopMove {
        let last = self.stops.len().saturating_sub(1);
        self.current = (self.current + 1).min(last);
        let ranges = self.current_ranges().to_vec();
        if self.current == last {
            StopMove::Finish(ranges)
        } else {
            StopMove::Select(ranges)
        }
    }

    /// Moves to the previous stop; stays on the first placeholder.
    pub fn previous_stop(&mut self) -> StopMove {
        self.current = self.current.saturating_sub(1);
        StopMove::Select(self.current_ranges().to_vec())
    }

    /// Whether a selection (or caret) still lies inside the snippet. While the
    /// insertion edit is pending, every selection counts as inside.
    #[must_use]
    pub const fn contains(&self, selection: &Range<usize>) -> bool {
        self.is_pending()
            || (self.bounds.start <= selection.start && selection.end <= self.bounds.end)
    }
}

/// Smallest edit that turns `before` into `after`.
///
/// The common prefix and suffix (on character boundaries) are left out. Editors report some changes,
/// such as committed IME compositions, as one edit over the whole document;
/// this recovers the part that actually changed.
#[must_use]
pub fn shrink_edit(before: &str, after: &str) -> SnippetEdit {
    let mut prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !(before.is_char_boundary(prefix) && after.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max_suffix = before.len().min(after.len()) - prefix;
    let mut suffix = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    while !(before.is_char_boundary(before.len() - suffix)
        && after.is_char_boundary(after.len() - suffix))
    {
        suffix -= 1;
    }
    SnippetEdit {
        start: prefix,
        old_end: before.len() - suffix,
        new_end: after.len() - suffix,
    }
}

/// Maps a range that grows when text is inserted at either edge (the active
/// stop and the snippet bounds).
fn map_inclusive(range: &Range<usize>, edit: SnippetEdit) -> Range<usize> {
    let SnippetEdit {
        start,
        old_end,
        new_end,
    } = edit;
    let mapped_start = if range.start <= start {
        range.start
    } else if range.start >= old_end {
        range.start - old_end + new_end
    } else {
        start
    };
    let mapped_end = if range.end < start {
        range.end
    } else if range.end >= old_end {
        range.end - old_end + new_end
    } else {
        new_end
    };
    mapped_start..mapped_end.max(mapped_start)
}

/// Maps a range that does not take text inserted at its edges (inactive stops).
/// Empty ranges at the insertion point move behind the inserted text.
fn map_exclusive(range: &Range<usize>, edit: SnippetEdit) -> Range<usize> {
    let SnippetEdit {
        start,
        old_end,
        new_end,
    } = edit;
    let mapped_start = if range.start < start {
        range.start
    } else if range.start >= old_end {
        range.start - old_end + new_end
    } else {
        new_end
    };
    let mapped_end = if range.end <= start {
        range.end
    } else if range.end >= old_end {
        range.end - old_end + new_end
    } else {
        start
    };
    mapped_start..mapped_end.max(mapped_start)
}

#[cfg(test)]
mod tests;
