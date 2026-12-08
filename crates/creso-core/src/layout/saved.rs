//! Converts a [`SplitTree`] to and from the preorder [`LayoutNode`] list saved in sessions.

use std::path::{Path, PathBuf};

use super::tree::first_pane_id;
use super::{
    EditorPane, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, PaneId, SplitAxis, SplitNode, SplitTree,
};
use crate::DocumentId;
use crate::editor_session::{LayoutNode, SavedAxis};
use crate::layout::DEFAULT_SPLIT_RATIO;

/// Deepest split nesting read back; a deeper (damaged) list is not restored.
const MAX_SAVED_DEPTH: usize = 64;

impl From<SplitAxis> for SavedAxis {
    fn from(axis: SplitAxis) -> Self {
        match axis {
            SplitAxis::Horizontal => Self::Horizontal,
            SplitAxis::Vertical => Self::Vertical,
        }
    }
}

impl From<SavedAxis> for SplitAxis {
    fn from(axis: SavedAxis) -> Self {
        match axis {
            SavedAxis::Horizontal => Self::Horizontal,
            SavedAxis::Vertical => Self::Vertical,
        }
    }
}

impl SplitTree {
    /// The panes as preorder nodes and the index of the focused pane among them. `path_of`
    /// names each tab's file; tabs without one and preview tabs are left out.
    pub fn to_saved(
        &self,
        path_of: impl Fn(DocumentId) -> Option<PathBuf>,
    ) -> (Vec<LayoutNode>, usize) {
        let mut nodes = Vec::new();
        let mut pane_index = 0;
        let mut focused = 0;
        save_node(
            &self.root,
            self.focused_pane,
            &path_of,
            &mut nodes,
            &mut pane_index,
            &mut focused,
        );
        (nodes, focused)
    }

    /// Rebuilds a tree from saved `nodes`. Tabs whose file `doc_of` does not know are dropped and
    /// panes left without tabs disappear. `None` when no tab is left or the list is damaged.
    pub fn from_saved(
        nodes: &[LayoutNode],
        focused_pane: usize,
        doc_of: impl Fn(&Path) -> Option<DocumentId>,
    ) -> Option<Self> {
        let mut builder = Builder {
            nodes,
            doc_of,
            next_node: 0,
            pane_index: 0,
            focused_index: focused_pane,
            focused: None,
            next_pane_id: 1,
            next_split_id: 1,
        };
        let root = builder.build(0).ok()?;
        if builder.next_node != nodes.len() {
            return None;
        }
        let root = root?;
        let focused_pane = builder.focused.or_else(|| first_pane_id(&root))?;
        Some(Self {
            root,
            focused_pane,
            next_pane_id: builder.next_pane_id,
            next_split_id: builder.next_split_id,
        })
    }
}

fn save_node(
    node: &SplitNode,
    focused_pane: PaneId,
    path_of: &impl Fn(DocumentId) -> Option<PathBuf>,
    out: &mut Vec<LayoutNode>,
    pane_index: &mut usize,
    focused: &mut usize,
) {
    match node {
        SplitNode::Leaf(pane) => {
            let mut tabs: Vec<PathBuf> = Vec::new();
            for path in pane.tabs.iter().filter_map(|id| path_of(*id)) {
                if !tabs.contains(&path) {
                    tabs.push(path);
                }
            }
            let active = pane
                .active_doc
                .and_then(path_of)
                .filter(|path| tabs.contains(path));
            if pane.id == focused_pane {
                *focused = *pane_index;
            }
            *pane_index += 1;
            out.push(LayoutNode::pane(tabs, active));
        }
        SplitNode::Split {
            axis,
            ratio,
            first,
            second,
            ..
        } => {
            out.push(LayoutNode::split((*axis).into(), *ratio));
            save_node(first, focused_pane, path_of, out, pane_index, focused);
            save_node(second, focused_pane, path_of, out, pane_index, focused);
        }
    }
}

/// A saved node list that does not describe a tree.
#[derive(Debug)]
struct Damaged;

struct Builder<'a, F> {
    nodes: &'a [LayoutNode],
    doc_of: F,
    next_node: usize,
    pane_index: usize,
    focused_index: usize,
    focused: Option<PaneId>,
    next_pane_id: u64,
    next_split_id: u64,
}

impl<F: Fn(&Path) -> Option<DocumentId>> Builder<'_, F> {
    /// The subtree at the next node, `None` when nothing of it is left.
    fn build(&mut self, depth: usize) -> Result<Option<SplitNode>, Damaged> {
        if depth > MAX_SAVED_DEPTH {
            return Err(Damaged);
        }
        let node = self.nodes.get(self.next_node).ok_or(Damaged)?;
        self.next_node += 1;
        let Some(axis) = node.split else {
            return Ok(self.build_pane(node));
        };
        let first = self.build(depth + 1)?;
        let second = self.build(depth + 1)?;
        Ok(match (first, second) {
            (Some(first), Some(second)) => {
                let id = self.next_split_id;
                self.next_split_id += 1;
                let ratio = if node.ratio.is_finite() {
                    node.ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
                } else {
                    DEFAULT_SPLIT_RATIO
                };
                Some(SplitNode::Split {
                    id,
                    axis: axis.into(),
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                })
            }
            (Some(only), None) | (None, Some(only)) => Some(only),
            (None, None) => None,
        })
    }

    fn build_pane(&mut self, node: &LayoutNode) -> Option<SplitNode> {
        let index = self.pane_index;
        self.pane_index += 1;
        let mut tabs: Vec<DocumentId> = Vec::new();
        for id in node.tabs.iter().filter_map(|path| (self.doc_of)(path)) {
            if !tabs.contains(&id) {
                tabs.push(id);
            }
        }
        let last = *tabs.last()?;
        let active = node
            .active
            .as_deref()
            .and_then(|path| (self.doc_of)(path))
            .filter(|id| tabs.contains(id))
            .unwrap_or(last);
        let id = PaneId::new(self.next_pane_id);
        self.next_pane_id += 1;
        if index == self.focused_index {
            self.focused = Some(id);
        }
        let mut pane = EditorPane::new(id);
        pane.tabs = tabs;
        pane.active_doc = Some(active);
        Some(SplitNode::Leaf(pane))
    }
}
