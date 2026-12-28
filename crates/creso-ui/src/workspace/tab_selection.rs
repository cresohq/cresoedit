//! Editor tab-bar multi-select (click / shift+click range) and close-selected.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};

use creso_core::{DocumentId, PaneId};
use creso_kit::{ClickEvent, Context, ScrollHandle, Window};

use super::CresoWorkspace;

/// Tab-bar multi-select, queued multi-close, and per-pane scroll handles.
#[derive(Default)]
pub(crate) struct TabBarUiState {
    /// Remaining tabs to close after the current dirty-guard (`pending_close`) is resolved.
    pub(crate) pending_close_queue: VecDeque<DocumentId>,
    pub(crate) pending_close_pane: Option<PaneId>,
    /// Multi-selected editor tabs within [`Self::selected_pane`].
    pub(crate) selected: HashSet<DocumentId>,
    pub(crate) selected_pane: Option<PaneId>,
    pub(crate) selection_anchor: Option<DocumentId>,
    /// Per-pane horizontal scroll handles (`RefCell` for `&self` render).
    pub(crate) scrolls: RefCell<HashMap<PaneId, ScrollHandle>>,
    /// Pane and drop zone under an active drag, drawn as an overlay by that pane.
    pub(crate) drag_hover: Option<crate::split_view::DragHoverTarget>,
    /// One retained view per pane (see [`crate::split_view::PaneView`]).
    pub(crate) pane_views: HashMap<PaneId, creso_kit::Entity<crate::split_view::PaneView>>,
}

/// Computes a shift-click range selection over an ordered tab strip.
///
/// Returns `(selected_ids, anchor)`. When `anchor` is missing or not in the
/// list, selection collapses to just `target` and that becomes the new anchor.
pub(super) fn select_tab_range(
    ordered: &[DocumentId],
    anchor: Option<DocumentId>,
    target: DocumentId,
) -> (HashSet<DocumentId>, DocumentId) {
    let anchor_id = anchor.unwrap_or(target);
    let Some(start) = ordered.iter().position(|id| *id == anchor_id) else {
        return (HashSet::from([target]), target);
    };
    let Some(end) = ordered.iter().position(|id| *id == target) else {
        return (HashSet::from([target]), anchor_id);
    };
    let (lo, hi) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let selected: HashSet<DocumentId> = ordered
        .iter()
        .skip(lo)
        .take(hi.saturating_sub(lo).saturating_add(1))
        .copied()
        .collect();
    (selected, anchor_id)
}

impl CresoWorkspace {
    /// Handles a left-click on an editor tab, including shift+click range select.
    pub(crate) fn handle_tab_click(
        &mut self,
        pane_id: PaneId,
        doc_id: DocumentId,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let mods = event.modifiers();
        if mods.shift {
            self.select_tab_range_to(pane_id, doc_id);
            // Activate the clicked end of the range without collapsing the selection.
            self.activate_tab_in_pane(pane_id, doc_id, window, cx);
            return;
        }

        self.set_single_tab_selection(pane_id, doc_id);
        self.activate_tab_in_pane(pane_id, doc_id, window, cx);
    }

    pub(crate) fn set_single_tab_selection(&mut self, pane_id: PaneId, doc_id: DocumentId) {
        self.tab_bar.selected_pane = Some(pane_id);
        self.tab_bar.selected.clear();
        self.tab_bar.selected.insert(doc_id);
        self.tab_bar.selection_anchor = Some(doc_id);
    }

    pub(super) fn select_tab_range_to(&mut self, pane_id: PaneId, target: DocumentId) {
        let ordered: Vec<DocumentId> = self
            .layout
            .pane(pane_id)
            .map_or_default(|pane| pane.visible_tabs().collect());

        let anchor = if self.tab_bar.selected_pane == Some(pane_id) {
            self.tab_bar.selection_anchor
        } else {
            None
        };
        let (selected, new_anchor) = select_tab_range(&ordered, anchor, target);
        self.tab_bar.selected_pane = Some(pane_id);
        self.tab_bar.selected = selected;
        self.tab_bar.selection_anchor = Some(new_anchor);
    }

    /// Closes every selected tab in `pane_id` (or just `fallback` when selection is empty).
    pub(crate) fn request_close_selected_or_tab(
        &mut self,
        pane_id: PaneId,
        fallback: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let multi = self.tab_bar.selected_pane == Some(pane_id)
            && self.tab_bar.selected.len() > 1
            && self.tab_bar.selected.contains(&fallback);
        let mut to_close: Vec<DocumentId> = if multi {
            self.layout.pane(pane_id).map_or_default(|pane| {
                pane.visible_tabs()
                    .filter(|id| self.tab_bar.selected.contains(id))
                    .collect()
            })
        } else {
            vec![fallback]
        };

        if to_close.is_empty() {
            to_close.push(fallback);
        }

        self.tab_bar.selected.clear();
        self.tab_bar.selection_anchor = None;
        self.tab_bar.selected_pane = None;
        self.tab_bar.pending_close_queue.clear();

        let Some(first) = to_close.first().copied() else {
            return;
        };
        for doc_id in to_close.into_iter().skip(1) {
            self.tab_bar.pending_close_queue.push_back(doc_id);
        }
        self.tab_bar.pending_close_pane = Some(pane_id);
        // Further tabs continue from `force_close_tab` / pane-only close once this one finishes.
        self.request_close_tab_in_pane(pane_id, first, window, cx);
    }

    /// Continues a multi-tab close after the current dirty-guard is resolved.
    pub(crate) fn drain_pending_close_queue(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(pane_id) = self.tab_bar.pending_close_pane else {
            self.tab_bar.pending_close_queue.clear();
            return;
        };
        while let Some(next) = self.tab_bar.pending_close_queue.pop_front() {
            if !self
                .layout
                .pane(pane_id)
                .is_some_and(|pane| pane.contains(next))
            {
                continue;
            }
            self.request_close_tab_in_pane(pane_id, next, window, cx);
            if self.modal.pending_close.is_some() {
                return;
            }
        }
        self.tab_bar.pending_close_pane = None;
    }

    pub(crate) fn forget_closed_tab_selection(&mut self, doc_id: DocumentId) {
        self.tab_bar.selected.remove(&doc_id);
        if self.tab_bar.selection_anchor == Some(doc_id) {
            self.tab_bar.selection_anchor = self.tab_bar.selected.iter().next().copied();
        }
        if self.tab_bar.selected.is_empty() {
            self.tab_bar.selected_pane = None;
            self.tab_bar.selection_anchor = None;
        }
        self.tab_bar.pending_close_queue.retain(|id| *id != doc_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: u64) -> DocumentId {
        DocumentId::new(raw)
    }

    #[test]
    fn range_select_forward_and_backward() {
        let ordered = vec![id(1), id(2), id(3), id(4)];
        let (selected, anchor) = select_tab_range(&ordered, Some(id(2)), id(4));
        assert_eq!(anchor, id(2));
        assert_eq!(selected, HashSet::from([id(2), id(3), id(4)]));

        let (selected, _) = select_tab_range(&ordered, Some(id(4)), id(2));
        assert_eq!(selected, HashSet::from([id(2), id(3), id(4)]));
    }

    #[test]
    fn range_select_without_anchor_selects_target() {
        let ordered = vec![id(1), id(2)];
        let (selected, anchor) = select_tab_range(&ordered, None, id(2));
        assert_eq!(selected, HashSet::from([id(2)]));
        assert_eq!(anchor, id(2));
    }

    #[test]
    fn range_select_unknown_anchor_falls_back_to_target() {
        let ordered = vec![id(1), id(2)];
        let (selected, anchor) = select_tab_range(&ordered, Some(id(99)), id(2));
        assert_eq!(selected, HashSet::from([id(2)]));
        assert_eq!(anchor, id(2));
    }

    #[test]
    fn range_select_single_tab() {
        let ordered = vec![id(1), id(2), id(3)];
        let (selected, anchor) = select_tab_range(&ordered, Some(id(2)), id(2));
        assert_eq!(selected, HashSet::from([id(2)]));
        assert_eq!(anchor, id(2));
    }

    #[test]
    fn range_from_opened_tab_covers_previous_active() {
        // After opening file 4, the open path must set the anchor to 4 so
        // shift-clicking file 1 selects the range instead of jumping back.
        let ordered = vec![id(1), id(2), id(3), id(4)];
        let (selected, anchor) = select_tab_range(&ordered, Some(id(4)), id(1));
        assert_eq!(anchor, id(4));
        assert_eq!(selected, HashSet::from([id(1), id(2), id(3), id(4)]));
    }

    #[test]
    fn stale_anchor_on_same_tab_collapses_instead_of_ranging() {
        // Documents the bug when open forgot to move the anchor: shift-clicking
        // the old tab only re-selects that tab (then activation switches to it).
        let ordered = vec![id(1), id(2), id(3), id(4)];
        let (selected, anchor) = select_tab_range(&ordered, Some(id(1)), id(1));
        assert_eq!(anchor, id(1));
        assert_eq!(selected, HashSet::from([id(1)]));
    }
}
