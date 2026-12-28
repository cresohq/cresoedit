//! Select every literal occurrence of the selection (or the word under the caret) at once.

use std::ops::Range;

use creso_kit::component::input::{EditorState, RopeExt as _};
use creso_kit::{Context, Entity, WeakEntity};

use super::CresoWorkspace;
use super::selection_occurrences::{matching_ranges, selectable_ranges};

#[cfg(test)]
mod tests;

/// Cursors to place for Select All Occurrences.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct OccurrencePlan {
    /// The selection that stays primary: the original selection or the word under the caret.
    pub(super) primary: Range<usize>,
    /// Additional selections, starting after `primary` and wrapping to the start of the text.
    pub(super) others: Vec<Range<usize>>,
    /// Whether matches were dropped to stay within the cursor limit.
    pub(super) truncated: bool,
}

/// Plans one selection per literal occurrence of `selection` in `text`, at most `max_cursors`.
///
/// An empty `selection` selects the word under the caret first. Returns `None` when there is
/// nothing to search for. Matching is the same as Select Next Occurrence.
pub(super) fn all_occurrences_plan(
    text: &str,
    selection: Range<usize>,
    max_cursors: usize,
) -> Option<OccurrencePlan> {
    let primary = if selection.is_empty() {
        word_range_at(text, selection.start)?
    } else {
        selection
    };
    text.get(primary.clone())
        .filter(|needle| !needle.is_empty())?;

    let matches = matching_ranges(text, primary.clone());
    let mut others = selectable_ranges(&matches, primary.clone());
    let limit = max_cursors.saturating_sub(1);
    let truncated = others.len() > limit;
    others.truncate(limit);
    Some(OccurrencePlan {
        primary,
        others,
        truncated,
    })
}

/// Returns the identifier-like word (letters, digits, `_`) touching `offset`.
pub(super) fn word_range_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let is_word = |c: &char| c.is_alphanumeric() || *c == '_';
    let before = text.get(..offset)?;
    let after = text.get(offset..)?;
    let start = offset.saturating_sub(
        before
            .chars()
            .rev()
            .take_while(is_word)
            .map(char::len_utf8)
            .sum(),
    );
    let end = offset.saturating_add(after.chars().take_while(is_word).map(char::len_utf8).sum());
    (start < end).then_some(start..end)
}

/// Editor state when the scan started; the result is dropped if any of it changed.
pub(super) struct AllOccurrencesSource {
    pub(super) state: WeakEntity<EditorState>,
    pub(super) revision: u64,
    pub(super) selection: Range<usize>,
    pub(super) reversed: bool,
}

impl AllOccurrencesSource {
    pub(super) fn matches(
        &self,
        state: &Entity<EditorState>,
        revision: u64,
        cx: &Context<'_, CresoWorkspace>,
    ) -> bool {
        let editor = state.read(cx);
        self.state == state.downgrade()
            && self.revision == revision
            && editor.selected_range() == self.selection
            && editor.is_selection_reversed() == self.reversed
    }
}

/// Opens folds that hide either end of `range`.
pub(super) fn unfold_range(
    editor: &mut EditorState,
    range: &Range<usize>,
    cx: &mut Context<'_, EditorState>,
) {
    let start = editor.text().offset_to_position(range.start);
    let end = editor.text().offset_to_position(range.end);
    editor.unfold_at(start, cx);
    editor.unfold_at(end, cx);
}
