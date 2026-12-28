//! CresoEdit patch: sending the platform adapter only what changed.
//!
//! A window builds its whole accessibility tree every frame, and an editor's tree
//! holds a node for every line of its file. AccessKit takes updates that hold only the
//! new and changed nodes, so [`SentTree`] compares the tree with the one the adapter
//! holds. Nodes are shared between frames ([`Rc`]): one drawn again from the last frame,
//! or kept by its element, is the same allocation and needs no comparison.
//!
//! An adapter that was activated since the last update starts over with an initial tree
//! and gets a whole one; [`Activations`] counts how often that happened.

use super::{A11y, ROOT_NODE_ID};
use crate::PlatformWindow;
use accesskit::{Node, NodeId, TreeUpdate};
use gpui_util::collections::FxHashMap;
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

/// A frame's whole tree, rooted at [`ROOT_NODE_ID`].
pub(crate) struct SharedTree {
    pub(crate) nodes: Vec<(NodeId, Rc<Node>)>,
    pub(crate) focus: NodeId,
}

/// How often the platform adapter was activated. It may be on another thread.
#[derive(Clone, Default)]
pub(crate) struct Activations(Arc<AtomicU64>);

impl Activations {
    pub(crate) fn count(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn get(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Whether the platform adapter holds the last frame's tree.
#[derive(Default)]
pub(crate) struct SentTree {
    pub(crate) activations: Activations,
    /// The activation whose adapter took the last frame's tree.
    synced: Option<u64>,
}

impl SentTree {
    /// Notes that a frame's tree was not sent: the next update is a whole tree.
    pub(crate) fn forget(&mut self) {
        self.synced = None;
    }
}

impl A11y {
    /// Sends the tree of the frame that just ended. `previous` is the tree before it.
    pub(crate) fn send(&mut self, previous: Option<SharedTree>, window: &dyn PlatformWindow) {
        let Some(tree) = &self.debug.last_tree_update else {
            return;
        };
        let activations = self.sent.activations.clone();
        let synced = self.sent.synced.take();
        let taken = &mut self.sent.synced;
        window.a11y_tree_update_with(&mut || {
            let activation = activations.get();
            let base = previous.as_ref().filter(|_| synced == Some(activation));
            *taken = Some(activation);
            let update = tree.update_since(base);
            log::debug!(
                "Sending a11y tree update: {} of {} nodes",
                update.nodes.len(),
                tree.nodes.len()
            );
            update
        });
    }
}

impl SharedTree {
    /// The update that turns `base` into this tree: the nodes that are new or differ. A
    /// removed node needs no entry, because its parent's children differ. Without
    /// `base`, the whole tree.
    pub(crate) fn update_since(&self, base: Option<&SharedTree>) -> TreeUpdate {
        let nodes = match base {
            Some(base) => self.changed_since(base),
            None => self
                .nodes
                .iter()
                .map(|(id, node)| (*id, Node::clone(node)))
                .collect(),
        };
        TreeUpdate {
            nodes,
            tree: Some(accesskit::TreeInfo::new(ROOT_NODE_ID)),
            tree_id: accesskit::TreeId::ROOT,
            focus: self.focus,
        }
    }

    fn changed_since(&self, base: &SharedTree) -> Vec<(NodeId, Node)> {
        // Both trees list their nodes in drawing order, so a node is nearly always where
        // the one before it was, plus one. Only a node that was added, removed, or moved
        // is looked up.
        let mut by_id: Option<FxHashMap<NodeId, usize>> = None;
        let mut next = 0;
        let mut changed = Vec::new();
        for (id, node) in &self.nodes {
            let at = match base.nodes.get(next) {
                Some((base_id, _)) if base_id == id => Some(next),
                _ => by_id
                    .get_or_insert_with(|| {
                        let ids = base.nodes.iter().enumerate();
                        ids.map(|(index, (id, _))| (*id, index)).collect()
                    })
                    .get(id)
                    .copied(),
            };
            let old = at.and_then(|at| {
                next = at + 1;
                base.nodes.get(at)
            });
            if old.is_none_or(|(_, old)| !Rc::ptr_eq(old, node) && old != node) {
                changed.push((*id, Node::clone(node)));
            }
        }
        changed
    }
}
