//! CresoEdit patch: typing the opener of a closing pair while text is selected
//! wraps the selection in the pair instead of replacing it.

use std::ops::Range;

use gpui::{Context, Window};

use super::{
    InputBaseState, cursor::CursorSelection, kind::InputModeKind, undo_manager::EditIntent,
};

/// What a wrap does, decided against the text before the edit.
struct SurroundPlan {
    edits: Vec<(Range<usize>, String)>,
    /// The selections afterwards, in document order.
    selections: Vec<CursorSelection>,
    /// The opener and closer ranges that empty cursors closed automatically.
    pairs: Vec<(Range<usize>, Range<usize>)>,
}

impl<M: InputModeKind> InputBaseState<M> {
    /// The closer to wrap the selections in when `text` is typed, or `None`
    /// to replace them as usual.
    ///
    /// Runs on every typed character, so it bails out before any allocation
    /// or language lookup unless a selection is non-empty and `text` is one
    /// character. `explicit_range` is a range the platform passed with the
    /// text: it only counts as typing when it is the one selection itself.
    pub(super) fn surround_closer(
        &self,
        explicit_range: bool,
        range: &Range<usize>,
        text: &str,
    ) -> Option<String> {
        let mut chars = text.chars();
        if !self.mode.is_surround_selection()
            || self.silent_replace_text
            || self.replaying_history
            || self.ime_marked_range.is_some()
            || chars.next().is_none()
            || chars.next().is_some()
            || !self
                .selections
                .iter()
                .any(|selection| !selection.is_empty())
            || (explicit_range && !(self.selections.is_single() && *range == self.selected_range()))
            || !self.token_spans().is_empty()
        {
            return None;
        }
        let rules = self.mode.language_config()?;
        rules
            .closing_pairs()
            .find(|(open, _, _)| *open == text)
            .map(|(_, close, _)| close.to_string())
    }

    /// Wrap every non-empty selection in `open` and `close` and keep it
    /// selected inside the pair. Empty cursors type `open` with the usual
    /// automatic closing. One undo step reverts the whole edit.
    pub(super) fn surround_selections(
        &mut self,
        open: &str,
        close: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selections.merge_overlapping();
        let before: Vec<CursorSelection> = self.selections.iter().copied().collect();
        let SurroundPlan {
            edits,
            selections: mut after,
            pairs,
        } = self.plan_surround(&before, open, close);
        if let Some(active) = before.first()
            && let Some(index) = after.iter().position(|s| s.id == active.id)
        {
            after.swap(0, index);
        }

        self.undo_manager.begin_transaction_with(EditIntent::Atomic);
        self.undo_manager
            .record_selections(before.clone(), before.clone());
        self.replace_text_in_ranges(&edits, window, cx);
        for (open, close) in pairs {
            self.mode.track_auto_closed_pair(open, close);
        }
        self.undo_manager
            .record_auto_closed_pairs_after(self.mode.auto_closed_pairs().clone());
        self.selections.replace_all(after);
        self.update_preferred_column();
        self.undo_manager
            .record_selections(before, self.selections.iter().copied().collect());
        self.undo_manager.commit_transaction();
        cx.notify();
    }

    /// Plans the wrap of `selections`, which must not overlap or touch.
    fn plan_surround(
        &self,
        selections: &[CursorSelection],
        open: &str,
        close: &str,
    ) -> SurroundPlan {
        let mut ordered = selections.to_vec();
        ordered.sort_by_key(|selection| selection.start);
        let mut edits = Vec::with_capacity(ordered.len() * 2);
        let mut after = Vec::with_capacity(ordered.len());
        let mut pairs = Vec::new();
        // Bytes inserted before the current selection by the earlier ones.
        let mut shift = 0;
        for selection in ordered {
            let mut next = selection;
            if selection.is_empty() {
                let at = selection.start;
                let cursor = at + shift + open.len();
                let pair = self
                    .mode
                    .is_auto_close()
                    .then(|| self.auto_close_pair_at(at, open))
                    .flatten();
                if let Some((open_len, closer)) = pair {
                    edits.push((at..at, format!("{open}{closer}")));
                    pairs.push((cursor - open_len..cursor, cursor..cursor + closer.len()));
                    shift += open.len() + closer.len();
                } else {
                    edits.push((at..at, open.to_string()));
                    shift += open.len();
                }
                next.place_at(cursor, None);
            } else {
                edits.push((selection.start..selection.start, open.to_string()));
                edits.push((selection.end..selection.end, close.to_string()));
                next.start = selection.start + shift + open.len();
                next.end = selection.end + shift + open.len();
                next.column_anchor = None;
                shift += open.len() + close.len();
            }
            after.push(next);
        }
        SurroundPlan {
            edits,
            selections: after,
            pairs,
        }
    }
}
