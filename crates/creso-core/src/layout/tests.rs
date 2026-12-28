use std::error::Error;

use super::{
    DEFAULT_SPLIT_RATIO, DropZone, EditorPane, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, PaneId, SplitAxis,
    SplitNode, SplitTree, detect_drop_zone,
};
use crate::DocumentId;

#[test]
fn browsing_reuses_a_preview_and_editing_keeps_the_tab() {
    let mut pane = super::EditorPane::new(super::PaneId::new(1));
    let first = DocumentId::new(1);
    let second = DocumentId::new(2);
    assert_eq!(pane.show_preview(first), None);
    assert_eq!(pane.visible_tabs().collect::<Vec<_>>(), vec![first]);
    assert_eq!(pane.show_preview(second), Some(first));
    assert_eq!(pane.tabs, Vec::<DocumentId>::new());
    assert_eq!(pane.visible_tabs().collect::<Vec<_>>(), vec![second]);
    assert!(pane.pin_preview(second));
    assert!(!pane.pin_preview(second));
    assert_eq!(pane.show_preview(first), None);
    assert_eq!(pane.tabs, vec![second]);
    assert_eq!(pane.visible_tabs().collect::<Vec<_>>(), vec![second, first]);
    assert_eq!(pane.take_inactive_preview(), None);
    pane.next_tab();
    assert_eq!(pane.active_doc, Some(second));
    assert_eq!(pane.take_inactive_preview(), Some(first));
    assert_eq!(pane.preview, None);
    assert!(!pane.close_doc(first));
    assert_eq!(pane.active_doc, Some(second));
}

#[test]
fn switching_back_to_a_permanent_tab_dismisses_the_preview() {
    let mut pane = super::EditorPane::new(super::PaneId::new(1));
    let permanent = DocumentId::new(1);
    let browsed = DocumentId::new(2);

    pane.open_doc(permanent);
    assert_eq!(pane.show_preview(browsed), None);
    assert_eq!(
        pane.visible_tabs().collect::<Vec<_>>(),
        vec![permanent, browsed]
    );

    // Re-activating the already-open permanent tab must drop the ephemeral browse.
    assert_eq!(pane.show_preview(permanent), Some(browsed));
    assert_eq!(pane.preview, None);
    assert_eq!(pane.active_doc, Some(permanent));
    assert_eq!(pane.visible_tabs().collect::<Vec<_>>(), vec![permanent]);

    // select_doc + take_inactive_preview is the tab-click path.
    assert_eq!(pane.show_preview(browsed), None);
    assert!(pane.select_doc(permanent));
    assert_eq!(pane.take_inactive_preview(), Some(browsed));
    assert_eq!(pane.preview, None);
}

#[test]
fn detect_drop_zone_resolves_edges_corners_and_center() {
    // Interior resolves to Center.
    assert_eq!(
        detect_drop_zone(500.0, 200.0, 1000.0, 400.0),
        DropZone::Center
    );
    assert_eq!(
        detect_drop_zone(280.0, 200.0, 1000.0, 400.0),
        DropZone::Center
    );

    // Edge bands (< 28% from each edge).
    assert_eq!(
        detect_drop_zone(100.0, 200.0, 1000.0, 400.0),
        DropZone::Left
    );
    assert_eq!(
        detect_drop_zone(900.0, 200.0, 1000.0, 400.0),
        DropZone::Right
    );
    assert_eq!(detect_drop_zone(500.0, 50.0, 1000.0, 400.0), DropZone::Top);
    assert_eq!(
        detect_drop_zone(500.0, 350.0, 1000.0, 400.0),
        DropZone::Bottom
    );

    // Corners prefer whichever edge is closer proportionally.
    assert_eq!(detect_drop_zone(50.0, 80.0, 1000.0, 400.0), DropZone::Left);
    assert_eq!(detect_drop_zone(200.0, 20.0, 1000.0, 400.0), DropZone::Top);
    assert_eq!(
        detect_drop_zone(960.0, 350.0, 1000.0, 400.0),
        DropZone::Right
    );
    assert_eq!(
        detect_drop_zone(800.0, 390.0, 1000.0, 400.0),
        DropZone::Bottom
    );

    // Invalid dimensions fall back safely to Center.
    assert_eq!(detect_drop_zone(10.0, 10.0, 0.0, 100.0), DropZone::Center);
    assert_eq!(
        detect_drop_zone(f32::NAN, 10.0, 100.0, 100.0),
        DropZone::Center
    );
}

#[test]
fn editor_pane_tab_operations_work_cleanly() {
    let mut pane = EditorPane::new(PaneId::new(1));
    assert!(pane.is_empty());

    let d1 = DocumentId::new(1);
    let d2 = DocumentId::new(2);
    let d3 = DocumentId::new(3);

    pane.open_doc(d1);
    pane.open_doc(d2);
    pane.open_doc(d3);
    pane.open_doc(d2); // deduplicates and activates
    assert_eq!(pane.tabs, vec![d1, d2, d3]);
    assert_eq!(pane.active_doc, Some(d2));

    pane.next_tab();
    assert_eq!(pane.active_doc, Some(d3));
    pane.next_tab();
    assert_eq!(pane.active_doc, Some(d1));
    pane.prev_tab();
    assert_eq!(pane.active_doc, Some(d3));

    assert!(pane.select_doc(d2));
    assert!(!pane.select_doc(DocumentId::new(99)));

    assert!(pane.close_doc(d2));
    assert_eq!(pane.tabs, vec![d1, d3]);
    assert_eq!(pane.active_doc, Some(d3));
    assert!(pane.contains(d1));
    assert!(!pane.contains(d2));
}

#[test]
fn horizontal_and_vertical_splits_place_new_panes_on_expected_side() -> Result<(), Box<dyn Error>> {
    let mut tree = SplitTree::new();
    let root_pane = tree.focused_pane();
    let d1 = DocumentId::new(1);
    let d2 = DocumentId::new(2);
    let d3 = DocumentId::new(3);
    tree.open_in_focused(d1);

    // Drop Left -> Vertical split with new pane as `first`.
    let left_pane = tree.drop_document(root_pane, d2, DropZone::Left, None);
    assert_eq!(tree.pane_count(), 2);
    assert_eq!(tree.focused_pane(), left_pane);
    let SplitNode::Split {
        axis,
        first,
        second,
        ..
    } = tree.root()
    else {
        return Err("expected root to be Split".into());
    };
    assert_eq!(*axis, SplitAxis::Vertical);
    let SplitNode::Leaf(first_leaf) = first.as_ref() else {
        return Err("expected first child to be Leaf".into());
    };
    let SplitNode::Leaf(second_leaf) = second.as_ref() else {
        return Err("expected second child to be Leaf".into());
    };
    assert_eq!(first_leaf.id, left_pane);
    assert_eq!(second_leaf.id, root_pane);

    // Drop Bottom onto left_pane -> Horizontal split with new pane as `second`.
    let bottom_pane = tree.drop_document(left_pane, d3, DropZone::Bottom, None);
    assert_eq!(tree.pane_count(), 3);
    assert_eq!(tree.focused_pane(), bottom_pane);
    assert_eq!(tree.active_document(), Some(d3));
    assert_eq!(tree.all_pane_ids(), vec![left_pane, bottom_pane, root_pane]);
    Ok(())
}

#[test]
fn moving_tabs_across_panes_and_collapsing_empty_source() {
    let mut tree = SplitTree::new();
    let p1 = tree.focused_pane();
    let d1 = DocumentId::new(1);
    let d2 = DocumentId::new(2);
    tree.open_in_pane(p1, d1);
    tree.open_in_pane(p1, d2);

    // Dragging d2 from p1 to Right splits p1 and moves d2 out of p1.
    let p2 = tree.drop_document(p1, d2, DropZone::Right, Some(p1));
    assert_eq!(tree.pane_count(), 2);
    assert_eq!(tree.focused_pane(), p2);
    assert_eq!(tree.pane(p1).map(|p| p.tabs.as_slice()), Some(&[d1][..]));
    assert_eq!(tree.pane(p2).map(|p| p.tabs.as_slice()), Some(&[d2][..]));

    // Dragging the sole tab d2 from p2 onto p2's Top edge is a no-op.
    let unchanged = tree.drop_document(p2, d2, DropZone::Top, Some(p2));
    assert_eq!(unchanged, p2);
    assert_eq!(tree.pane_count(), 2);

    // Dragging d2 back to p1's Center collapses now-empty p2.
    let merged = tree.drop_document(p1, d2, DropZone::Center, Some(p2));
    assert_eq!(merged, p1);
    assert_eq!(tree.pane_count(), 1);
    assert_eq!(tree.focused_pane(), p1);
    assert_eq!(
        tree.pane(p1).map(|p| p.tabs.as_slice()),
        Some(&[d1, d2][..])
    );
}

#[test]
fn closing_last_tab_and_removing_doc_everywhere_auto_collapse() {
    let mut tree = SplitTree::new();
    let p1 = tree.focused_pane();
    let d1 = DocumentId::new(1);
    let d2 = DocumentId::new(2);
    tree.open_in_pane(p1, d1);
    tree.open_in_pane(p1, d2);

    let p2 = tree.drop_document(p1, d1, DropZone::Right, None);
    assert_eq!(tree.pane_count(), 2);
    assert!(tree.is_doc_open_anywhere(d1));

    // Removing d1 everywhere empties p2 (collapsing it) and leaves d2 in p1.
    tree.remove_doc_everywhere(d1);
    assert_eq!(tree.pane_count(), 1);
    assert_eq!(tree.focused_pane(), p1);
    assert!(!tree.is_doc_open_anywhere(d1));
    assert!(tree.is_doc_open_anywhere(d2));
    assert!(tree.pane(p2).is_none());

    // Closing the final remaining tab leaves the single root pane empty (never deletes root).
    assert!(tree.close_doc_in_pane(p1, d2));
    assert_eq!(tree.pane_count(), 1);
    assert!(!tree.close_pane(p1));
    assert_eq!(tree.active_document(), None);
}

#[test]
fn set_split_ratio_clamps_and_handles_non_finite() -> Result<(), Box<dyn Error>> {
    let mut tree = SplitTree::new();
    let p1 = tree.focused_pane();
    let d1 = DocumentId::new(1);
    let d2 = DocumentId::new(2);
    tree.open_in_pane(p1, d1);
    let _p2 = tree.drop_document(p1, d2, DropZone::Bottom, None);

    let SplitNode::Split { id, .. } = *tree.root() else {
        return Err("expected root Split".into());
    };

    assert!(tree.set_split_ratio(id, 0.01));
    let SplitNode::Split { ratio, .. } = *tree.root() else {
        return Err("expected root Split".into());
    };
    assert!((ratio - MIN_SPLIT_RATIO).abs() < f32::EPSILON);

    assert!(tree.set_split_ratio(id, 0.99));
    let SplitNode::Split { ratio, .. } = *tree.root() else {
        return Err("expected root Split".into());
    };
    assert!((ratio - MAX_SPLIT_RATIO).abs() < f32::EPSILON);

    assert!(tree.set_split_ratio(id, f32::NAN));
    let SplitNode::Split { ratio, .. } = *tree.root() else {
        return Err("expected root Split".into());
    };
    assert!((ratio - DEFAULT_SPLIT_RATIO).abs() < f32::EPSILON);

    assert!(!tree.set_split_ratio(9999, 0.5));
    Ok(())
}

#[test]
fn next_pane_cycles_through_the_panes_and_needs_a_split() {
    let mut tree = SplitTree::new();
    let first = tree.focused_pane();
    let (d1, d2, d3) = (DocumentId::new(1), DocumentId::new(2), DocumentId::new(3));
    tree.open_in_focused(d1);
    assert_eq!(tree.next_pane_id(), None, "one pane has no other pane");

    tree.open_in_focused(d2);
    let second = tree.drop_document(first, d2, DropZone::Right, Some(first));
    tree.open_in_pane(second, d3);
    let third = tree.drop_document(second, d3, DropZone::Bottom, Some(second));
    let order = tree.all_pane_ids();
    assert_eq!(order.len(), 3);

    let start = tree.focused_pane();
    let mut visited = Vec::new();
    for _ in 0..order.len() {
        let Some(next) = tree.next_pane_id() else {
            break;
        };
        assert!(tree.set_focused_pane(next));
        visited.push(next);
    }
    // Every pane once, ending where it started.
    let mut sorted = visited.clone();
    sorted.sort_by_key(|id| order.iter().position(|o| o == id));
    assert_eq!(sorted, order);
    assert_eq!(visited.last(), Some(&start));
    assert!(order.contains(&third));
}

#[test]
fn closing_a_pane_in_nested_splits_keeps_every_other_pane() {
    for closed in 0..4 {
        let mut tree = SplitTree::new();
        let root = tree.focused_pane();
        let docs = [1, 2, 3, 4].map(DocumentId::new);
        let [top_left, bottom_left, top_right, bottom_right] = docs;
        tree.open_in_focused(top_right);
        let left = tree.drop_document(root, top_left, DropZone::Left, None);
        tree.drop_document(left, bottom_left, DropZone::Bottom, None);
        tree.drop_document(root, bottom_right, DropZone::Bottom, None);
        let tabs = |tree: &SplitTree| -> Vec<Vec<DocumentId>> {
            let panes = tree.all_pane_ids().into_iter();
            panes
                .filter_map(|id| tree.pane(id).map(|pane| pane.tabs.clone()))
                .collect()
        };
        let mut expected: Vec<_> = docs.iter().map(|doc| vec![*doc]).collect();
        assert_eq!(tabs(&tree), expected);

        let pane = tree.all_pane_ids().get(closed).copied();
        assert!(pane.is_some_and(|pane| tree.close_pane(pane)), "{closed}");
        expected.remove(closed);
        assert_eq!(tabs(&tree), expected, "{closed}");
        assert!(tree.pane(tree.focused_pane()).is_some(), "{closed}");
        assert!(!tree.close_pane(PaneId::new(99)), "{closed}");
        assert_eq!(tabs(&tree), expected, "{closed}");
    }
}
