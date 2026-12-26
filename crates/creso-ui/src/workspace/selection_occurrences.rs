//! Highlight and extend literal selections in a single editor buffer.

use std::ops::Range;

use creso_core::DocumentId;
use gpui_kit::component::input::{
    EditorState, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
};
use gpui_kit::{Context, Focusable as _, Task, Window};

use super::select_all_occurrences::{
    AllOccurrencesSource, OccurrencePlan, all_occurrences_plan, unfold_range,
};
use super::{CresoWorkspace, EditorSlot};
use crate::actions::{SelectAllOccurrences, SelectNextOccurrence};
use creso_core::{MAX_SELECTION_OCCURRENCE_BYTES, MAX_SELECTION_OCCURRENCES};

#[derive(Clone, PartialEq, Eq)]
struct SourceSelection {
    revision: u64,
    range: Range<usize>,
    reversed: bool,
}

pub(super) struct SelectionOccurrences {
    highlights: RangeDecorationCollection,
    source: Option<SourceSelection>,
    scan: Option<Task<()>>,
    candidates: Vec<Range<usize>>,
    added: usize,
    has_added_occurrences: bool,
    /// Pending Select All Occurrences scan; dropping it cancels the scan.
    pub(super) select_all: Option<Task<()>>,
}

impl SelectionOccurrences {
    pub(super) fn new(editor: &mut EditorState, cx: &mut Context<'_, EditorState>) -> Self {
        Self {
            highlights: editor.create_range_decorations_collection(Vec::new(), cx),
            source: None,
            scan: None,
            candidates: Vec::new(),
            added: 0,
            has_added_occurrences: false,
            select_all: None,
        }
    }

    fn set_matches(
        &mut self,
        matches: Vec<Range<usize>>,
        selection: Range<usize>,
        cx: &mut gpui_kit::App,
    ) {
        self.scan = None;
        self.candidates = selectable_ranges(&matches, selection);
        self.highlights.set(
            matches
                .into_iter()
                .take(creso_core::MAX_SELECTION_OCCURRENCES)
                .map(|range| RangeDecoration::new(range).with_style(RangeDecorationStyle::Fill))
                .collect(),
            cx,
        );
    }

    /// Lets Escape collapse cursors added by another occurrence command, as after ⌘D.
    pub(super) const fn mark_added(&mut self) {
        self.has_added_occurrences = true;
    }

    fn finish(&mut self) -> bool {
        self.added = 0;
        std::mem::take(&mut self.has_added_occurrences)
    }
}

impl EditorSlot {
    fn source_selection(&self, cx: &Context<'_, CresoWorkspace>) -> SourceSelection {
        let editor = self.state.read(cx);
        SourceSelection {
            revision: self.revision,
            range: editor.selected_range(),
            reversed: editor.is_selection_reversed(),
        }
    }

    fn add_next_occurrence(&mut self, cx: &mut Context<'_, CresoWorkspace>) {
        let occurrences = &mut self.selection_occurrences;
        if let Some(range) = occurrences.candidates.get(occurrences.added).cloned() {
            occurrences.added += 1;
            occurrences.has_added_occurrences = true;
            self.state.update(cx, |editor, cx| {
                unfold_range(editor, &range, cx);
                editor.add_selection(range, cx);
            });
        }
    }
}

impl CresoWorkspace {
    pub(super) fn on_select_next_occurrence(
        &mut self,
        _: &SelectNextOccurrence,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        if !self
            .editors
            .get(&doc_id)
            .is_some_and(|slot| slot.state.read(cx).focus_handle(cx).is_focused(window))
        {
            return;
        }

        self.refresh_selection_occurrences(doc_id, cx);
        if let Some(slot) = self.editors.get_mut(&doc_id) {
            let occurrences = &mut slot.selection_occurrences;
            if occurrences.scan.is_some() {
                // A keystroke can arrive before the automatic highlight scan completes.
                // Apply the shortcut now so the next input edits every selected range.
                let editor = slot.state.read(cx);
                if editor.text().len() <= creso_core::MAX_SELECTION_OCCURRENCE_BYTES {
                    let selection = editor.selected_range();
                    let matches = matching_ranges(&editor.text().to_string(), selection.clone());
                    occurrences.set_matches(matches, selection, cx);
                }
            }
            slot.add_next_occurrence(cx);
        }
    }

    pub(super) fn on_select_all_occurrences(
        &mut self,
        _: &SelectAllOccurrences,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.select_all_occurrences(window, cx);
    }

    /// Selects every occurrence in the active editor. Matching runs on the background executor.
    pub(crate) fn select_all_occurrences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        let editor = slot.state.read(cx);
        if editor.text().len() > MAX_SELECTION_OCCURRENCE_BYTES {
            self.set_info(tr!(
                "workspace.selection_occurrences.file_is_too_large_to_select",
                max_selection_occurrence_bytes = MAX_SELECTION_OCCURRENCE_BYTES / (1024 * 1024)
            ));
            cx.notify();
            return;
        }
        let text = editor.text().clone();
        let selection = editor.selected_range();
        let reversed = editor.is_selection_reversed();
        let revision = slot.revision;
        slot.state.update(cx, |editor, cx| editor.focus(window, cx));

        let state = slot.state.downgrade();
        let search = selection.clone();
        slot.selection_occurrences.select_all = Some(cx.spawn(async move |workspace, cx| {
            let plan = cx
                .background_executor()
                .spawn(async move {
                    all_occurrences_plan(&text.to_string(), search, MAX_SELECTION_OCCURRENCES)
                })
                .await;
            let _ = workspace.update(cx, |workspace, cx| {
                let source = AllOccurrencesSource {
                    state,
                    revision,
                    selection,
                    reversed,
                };
                workspace.apply_occurrence_plan(doc_id, &source, plan, cx);
            });
        }));
    }

    fn apply_occurrence_plan(
        &mut self,
        doc_id: DocumentId,
        source: &AllOccurrencesSource,
        plan: Option<OccurrencePlan>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        slot.selection_occurrences.select_all = None;
        if !source.matches(&slot.state, slot.revision, cx) {
            return;
        }
        let Some(plan) = plan else {
            return;
        };
        let reversed = source.reversed && plan.primary == source.selection;
        slot.state.update(cx, |editor, cx| {
            unfold_range(editor, &plan.primary, cx);
            editor.set_selected_range_with_direction(plan.primary.clone(), reversed, cx);
            // `add_selection` scrolls to each new range. Adding them in reverse leaves the view
            // on the first match after the primary selection.
            for range in plan.others.iter().rev() {
                unfold_range(editor, range, cx);
                editor.add_selection(range.clone(), cx);
            }
        });
        if !plan.others.is_empty() {
            slot.selection_occurrences.mark_added();
        }
        if plan.truncated {
            self.set_info(tr!(
                "workspace.selection_occurrences.selected_the_first_occurrences_limit",
                max_selection_occurrences = MAX_SELECTION_OCCURRENCES
            ));
            cx.notify();
        }
    }

    pub(crate) fn finish_occurrence_selection(&mut self, doc_id: DocumentId) {
        if let Some(slot) = self.editors.get_mut(&doc_id) {
            slot.selection_occurrences.finish();
        }
    }

    pub(crate) fn escape_occurrence_selection(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        if !slot.state.read(cx).focus_handle(cx).is_focused(window)
            || !slot.selection_occurrences.finish()
        {
            return;
        }
        Self::force_close_completion_menu(&slot.state, &slot.completion_dismiss, cx);
        slot.state.update(cx, |editor, cx| {
            // The toolkit keeps the original selection active and tracks its caret through edits.
            let caret = editor.cursor();
            editor.set_selected_range(caret..caret, cx);
        });
        cx.stop_propagation();
    }

    pub(super) fn refresh_selection_occurrences(
        &mut self,
        doc_id: DocumentId,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        let source = slot.source_selection(cx);
        let occurrences = &mut slot.selection_occurrences;
        if occurrences.source.as_ref() == Some(&source) {
            return;
        }

        let selection = source.range.clone();
        occurrences.source = Some(source.clone());
        occurrences.scan = None;
        occurrences.candidates.clear();
        occurrences.added = 0;
        occurrences.highlights.clear(cx);
        if selection.is_empty()
            || slot.state.read(cx).text().len() > creso_core::MAX_SELECTION_OCCURRENCE_BYTES
        {
            return;
        }

        let state = slot.state.downgrade();
        let text = slot.state.read(cx).text().clone();
        occurrences.scan = Some(cx.spawn(async move |workspace, cx| {
            let search_range = selection.clone();
            let matches = cx
                .background_executor()
                .spawn(async move { matching_ranges(&text.to_string(), search_range) })
                .await;
            let _ = workspace.update(cx, |workspace, cx| {
                let Some(slot) = workspace.editors.get_mut(&doc_id) else {
                    return;
                };
                if slot.state == state
                    && slot.source_selection(cx) == source
                    && slot.selection_occurrences.scan.is_some()
                {
                    slot.selection_occurrences
                        .set_matches(matches, selection, cx);
                }
            });
        }));
    }
}

/// Find non-overlapping literal matches after the selection, then wrap to the start.
pub(super) fn matching_ranges(text: &str, selected: Range<usize>) -> Vec<Range<usize>> {
    let Some(needle) = text
        .get(selected.clone())
        .filter(|needle| !needle.is_empty())
    else {
        return Vec::new();
    };

    let splits_crlf = |offset: usize| {
        text.get(..offset)
            .is_some_and(|before| before.ends_with('\r'))
            && text
                .get(offset..)
                .is_some_and(|after| after.starts_with('\n'))
    };

    let suffix = text.get(selected.end..).unwrap_or_default();
    let prefix = text.get(..selected.start).unwrap_or_default();
    suffix
        .match_indices(needle)
        .map(|(offset, _)| selected.end + offset)
        .chain(prefix.match_indices(needle).map(|(offset, _)| offset))
        .map(|start| start..start + needle.len())
        .filter(|range| !splits_crlf(range.start) && !splits_crlf(range.end))
        .collect()
}

pub(super) fn selectable_ranges(
    matches: &[Range<usize>],
    selected: Range<usize>,
) -> Vec<Range<usize>> {
    // gpui-kit merges touching selections. Keep a gap so each edit replaces one match.
    let mut last_end = None;
    matches
        .iter()
        .filter(|range| {
            if range.end == selected.start
                || range.start == selected.end
                || last_end == Some(range.start)
            {
                return false;
            }
            last_end = Some(range.end);
            true
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{matching_ranges, selectable_ranges};

    #[test]
    fn matches_exact_text_and_wraps_in_document_order() {
        let text = "ä+\nÄ+\nä+\nä+";
        assert_eq!(matching_ranges(text, 8..11), vec![12..15, 0..3]);
    }

    #[test]
    fn matches_multiline_text_in_crlf_documents() {
        assert_eq!(matching_ranges("a\r\nb\r\na\r\nb", 0..4), vec![6..10]);
        assert_eq!(matching_ranges("\n\r\n\n", 0..1), vec![3..4]);
    }

    #[test]
    fn keeps_the_original_selection_out_of_the_matches() {
        assert_eq!(matching_ranges("aaaaa", 1..3), vec![3..5]);
        assert_eq!(
            matching_ranges("hello", 2..2),
            Vec::<std::ops::Range<usize>>::new()
        );
    }

    #[test]
    fn keeps_edits_independent_when_matches_touch() {
        let selected = 3..4;
        let matches = matching_ranges("aa aa aaa", selected.clone());
        assert_eq!(matches, vec![4..5, 6..7, 7..8, 8..9, 0..1, 1..2]);
        assert_eq!(
            selectable_ranges(&matches, selected),
            vec![6..7, 8..9, 0..1]
        );
    }

    #[test]
    fn supports_many_matches_without_a_limit() {
        let text = "word\n".repeat(2_000);
        let matches = matching_ranges(&text, 5..9);
        let selections = selectable_ranges(&matches, 5..9);
        assert_eq!(selections.len(), 1_999);
        assert_eq!(selections.first(), Some(&(10..14)));
        assert_eq!(selections.last(), Some(&(0..4)));
    }
}
