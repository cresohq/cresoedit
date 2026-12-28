//! One retained view per editor pane.
//!
//! The workspace used to render every pane inline, so anything that dirtied the workspace — even
//! scrolling the agent dock beside the editor — rebuilt every pane. As separate, cached views, a
//! pane is rebuilt only when something it read changed: the workspace notifying, or the editor
//! shown in it. A pane renders from a read of the workspace ([`RenderCx`]), so drawing one pane
//! never invalidates another.

use creso_core::{DocumentId, PaneId, SplitAxis, SplitNode};
use creso_kit::{Context, IntoElement, Render, Styled as _, WeakEntity, Window, div};

use crate::workspace::CresoWorkspace;
use crate::workspace::render_cx::RenderCx;

pub(crate) struct PaneView {
    pub(super) workspace: WeakEntity<CresoWorkspace>,
    pub(super) pane_id: PaneId,
}

impl Render for PaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PaneView");
        let pane_id = self.pane_id;
        let is_fullscreen = window.is_fullscreen();
        let Some(workspace) = self.workspace.upgrade() else {
            return div().size_full().into_any_element();
        };
        // Read, never update: an update while the window draws counts as a write to the
        // workspace and rebuilds every other view that read it, including the other panes.
        let render_cx = RenderCx::new(cx, self.workspace.clone());
        workspace
            .read(cx)
            .render_pane_view(pane_id, is_fullscreen, &render_cx)
    }
}

/// The pane in the top-left corner, whose tab bar holds that corner of the center area.
pub(super) fn top_left_pane(node: &SplitNode) -> PaneId {
    match node {
        SplitNode::Leaf(pane) => pane.id,
        SplitNode::Split { first, .. } => top_left_pane(first),
    }
}

/// The pane in the top-right corner.
pub(super) fn top_right_pane(node: &SplitNode) -> PaneId {
    match node {
        SplitNode::Leaf(pane) => pane.id,
        SplitNode::Split {
            axis,
            first,
            second,
            ..
        } => top_right_pane(match axis {
            // One above the other.
            SplitAxis::Horizontal => first,
            // Side by side.
            SplitAxis::Vertical => second,
        }),
    }
}

/// Whether a pane drawn before `pane_id` (depth-first, `first` before `second`) already shows
/// `doc_id`. An editor can only be drawn once, so later panes show a placeholder instead.
pub(super) fn shown_in_earlier_pane(node: &SplitNode, pane_id: PaneId, doc_id: DocumentId) -> bool {
    /// `Some(answer)` once `pane_id` is reached, `None` while still searching.
    fn walk(
        node: &SplitNode,
        pane_id: PaneId,
        doc_id: DocumentId,
        seen: &mut bool,
    ) -> Option<bool> {
        match node {
            SplitNode::Leaf(pane) if pane.id == pane_id => Some(*seen),
            SplitNode::Leaf(pane) => {
                *seen |= pane.active_doc == Some(doc_id);
                None
            }
            SplitNode::Split { first, second, .. } => {
                walk(first, pane_id, doc_id, seen).or_else(|| walk(second, pane_id, doc_id, seen))
            }
        }
    }
    walk(node, pane_id, doc_id, &mut false).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use creso_core::{DocumentId, EditorPane, PaneId, SplitAxis, SplitNode};

    use super::{shown_in_earlier_pane, top_left_pane, top_right_pane};

    fn leaf(id: u64, doc: Option<u64>) -> SplitNode {
        let mut pane = EditorPane::new(PaneId::new(id));
        if let Some(doc) = doc {
            pane.open_doc(DocumentId::new(doc));
        }
        SplitNode::Leaf(pane)
    }

    fn split(first: SplitNode, second: SplitNode) -> SplitNode {
        SplitNode::Split {
            id: 1,
            axis: SplitAxis::Vertical,
            ratio: 0.5,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    #[test]
    fn top_left_follows_first_children() {
        let tree = split(split(leaf(3, None), leaf(4, None)), leaf(2, None));
        assert_eq!(top_left_pane(&tree), PaneId::new(3));
        assert_eq!(top_left_pane(&leaf(9, None)), PaneId::new(9));
    }

    #[test]
    fn top_right_follows_the_axis_of_each_split() {
        let stacked = |first, second| SplitNode::Split {
            id: 2,
            axis: SplitAxis::Horizontal,
            ratio: 0.5,
            first: Box::new(first),
            second: Box::new(second),
        };
        assert_eq!(top_right_pane(&leaf(9, None)), PaneId::new(9));
        let columns = split(leaf(1, None), leaf(2, None));
        assert_eq!(top_right_pane(&columns), PaneId::new(2));
        let rows = stacked(leaf(1, None), leaf(2, None));
        assert_eq!(top_right_pane(&rows), PaneId::new(1));
        let right_column_split = split(leaf(1, None), stacked(leaf(2, None), leaf(3, None)));
        assert_eq!(top_right_pane(&right_column_split), PaneId::new(2));
        let columns_over_a_row = stacked(split(leaf(1, None), leaf(2, None)), leaf(3, None));
        assert_eq!(top_right_pane(&columns_over_a_row), PaneId::new(2));
    }

    #[test]
    fn only_later_panes_with_the_same_document_are_duplicates() {
        let doc = DocumentId::new(7);
        let tree = split(leaf(1, Some(7)), split(leaf(2, Some(8)), leaf(3, Some(7))));
        assert!(!shown_in_earlier_pane(&tree, PaneId::new(1), doc));
        assert!(!shown_in_earlier_pane(
            &tree,
            PaneId::new(2),
            DocumentId::new(8)
        ));
        assert!(shown_in_earlier_pane(&tree, PaneId::new(3), doc));
        assert!(!shown_in_earlier_pane(&tree, PaneId::new(99), doc));
    }
}
