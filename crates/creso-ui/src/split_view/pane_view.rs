//! One retained view per editor pane.
//!
//! The workspace used to render every pane inline, so anything that dirtied the workspace — even
//! scrolling the agent dock beside the editor — rebuilt every pane. As separate, cached views, a
//! pane is rebuilt only when something it read changed: the workspace notifying, or the editor
//! shown in it. A pane renders from a read of the workspace ([`RenderCx`]), so drawing one pane
//! never invalidates another.

use creso_core::{DocumentId, PaneId, SplitNode};
use gpui_kit::{Context, IntoElement, Render, Styled as _, WeakEntity, Window, div};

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

/// The pane in the top-left corner, which sits next to the macOS window controls.
pub(super) fn top_left_pane(node: &SplitNode) -> PaneId {
    match node {
        SplitNode::Leaf(pane) => pane.id,
        SplitNode::Split { first, .. } => top_left_pane(first),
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

    use super::{shown_in_earlier_pane, top_left_pane};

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
