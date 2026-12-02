use super::{DEFAULT_SPLIT_RATIO, DocumentId, EditorPane, PaneId, SplitAxis, SplitNode};

pub(super) fn find_pane(node: &SplitNode, pane_id: PaneId) -> Option<&EditorPane> {
    match node {
        SplitNode::Leaf(pane) => (pane.id == pane_id).then_some(pane),
        SplitNode::Split { first, second, .. } => {
            find_pane(first, pane_id).or_else(|| find_pane(second, pane_id))
        }
    }
}

pub(super) fn find_pane_mut(node: &mut SplitNode, pane_id: PaneId) -> Option<&mut EditorPane> {
    match node {
        SplitNode::Leaf(pane) => (pane.id == pane_id).then_some(pane),
        SplitNode::Split { first, second, .. } => {
            find_pane_mut(first, pane_id).or_else(|| find_pane_mut(second, pane_id))
        }
    }
}

pub(super) fn count_panes(node: &SplitNode) -> usize {
    match node {
        SplitNode::Leaf(_) => 1,
        SplitNode::Split { first, second, .. } => count_panes(first) + count_panes(second),
    }
}

pub(super) fn collect_pane_ids(node: &SplitNode, out: &mut Vec<PaneId>) {
    match node {
        SplitNode::Leaf(pane) => out.push(pane.id),
        SplitNode::Split { first, second, .. } => {
            collect_pane_ids(first, out);
            collect_pane_ids(second, out);
        }
    }
}

pub(super) fn first_pane_id(node: &SplitNode) -> Option<PaneId> {
    match node {
        SplitNode::Leaf(pane) => Some(pane.id),
        SplitNode::Split { first, second, .. } => {
            first_pane_id(first).or_else(|| first_pane_id(second))
        }
    }
}

pub(super) fn has_doc(node: &SplitNode, doc_id: DocumentId) -> bool {
    match node {
        SplitNode::Leaf(pane) => pane.contains(doc_id),
        SplitNode::Split { first, second, .. } => has_doc(first, doc_id) || has_doc(second, doc_id),
    }
}

pub(super) fn remove_doc_recursive(
    node: &mut SplitNode,
    doc_id: DocumentId,
    emptied: &mut Vec<PaneId>,
) {
    match node {
        SplitNode::Leaf(pane) => {
            if pane.close_doc(doc_id) && pane.is_empty() {
                emptied.push(pane.id);
            }
        }
        SplitNode::Split { first, second, .. } => {
            remove_doc_recursive(first, doc_id, emptied);
            remove_doc_recursive(second, doc_id, emptied);
        }
    }
}

pub(super) fn split_leaf(
    node: SplitNode,
    target_pane: PaneId,
    split_id: u64,
    axis: SplitAxis,
    pending_pane: &mut Option<EditorPane>,
    new_first: bool,
) -> SplitNode {
    match node {
        SplitNode::Leaf(existing) => {
            if existing.id == target_pane
                && let Some(new_pane) = pending_pane.take()
            {
                let existing_node = Box::new(SplitNode::Leaf(existing));
                let new_node = Box::new(SplitNode::Leaf(new_pane));
                let (first, second) = if new_first {
                    (new_node, existing_node)
                } else {
                    (existing_node, new_node)
                };
                SplitNode::Split {
                    id: split_id,
                    axis,
                    ratio: DEFAULT_SPLIT_RATIO,
                    first,
                    second,
                }
            } else {
                SplitNode::Leaf(existing)
            }
        }
        SplitNode::Split {
            id,
            axis: existing_axis,
            ratio,
            first,
            second,
        } => {
            let first_node =
                split_leaf(*first, target_pane, split_id, axis, pending_pane, new_first);
            let second_node = if pending_pane.is_some() {
                split_leaf(
                    *second,
                    target_pane,
                    split_id,
                    axis,
                    pending_pane,
                    new_first,
                )
            } else {
                *second
            };
            SplitNode::Split {
                id,
                axis: existing_axis,
                ratio,
                first: Box::new(first_node),
                second: Box::new(second_node),
            }
        }
    }
}

pub(super) fn remove_leaf(node: SplitNode, target_pane: PaneId) -> (Option<SplitNode>, bool) {
    match node {
        SplitNode::Leaf(pane) => {
            if pane.id == target_pane {
                (None, true)
            } else {
                (Some(SplitNode::Leaf(pane)), false)
            }
        }
        SplitNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let (next_first, removed_first) = remove_leaf(*first, target_pane);
            if removed_first {
                return match next_first {
                    Some(node_first) => (
                        Some(SplitNode::Split {
                            id,
                            axis,
                            ratio,
                            first: Box::new(node_first),
                            second,
                        }),
                        true,
                    ),
                    None => (Some(*second), true),
                };
            }

            let (next_second, removed_second) = remove_leaf(*second, target_pane);
            if removed_second {
                return match next_second {
                    Some(node_second) => (
                        Some(SplitNode::Split {
                            id,
                            axis,
                            ratio,
                            first: Box::new(next_first.unwrap_or_else(|| {
                                SplitNode::Leaf(EditorPane::new(PaneId::new(0)))
                            })),
                            second: Box::new(node_second),
                        }),
                        true,
                    ),
                    None => (next_first, true),
                };
            }

            match (next_first, next_second) {
                (Some(node_first), Some(node_second)) => (
                    Some(SplitNode::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(node_first),
                        second: Box::new(node_second),
                    }),
                    false,
                ),
                (Some(only), None) | (None, Some(only)) => (Some(only), false),
                (None, None) => (None, false),
            }
        }
    }
}

pub(super) fn update_split_ratio(node: &mut SplitNode, split_id: u64, ratio: f32) -> bool {
    match node {
        SplitNode::Leaf(_) => false,
        SplitNode::Split {
            id,
            ratio: current_ratio,
            first,
            second,
            ..
        } => {
            if *id == split_id {
                *current_ratio = ratio;
                true
            } else {
                update_split_ratio(first, split_id, ratio)
                    || update_split_ratio(second, split_id, ratio)
            }
        }
    }
}
