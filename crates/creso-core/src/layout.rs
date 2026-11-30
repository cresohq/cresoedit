//! Pure Rust split-pane layout tree for multi-pane editor workspaces.

use crate::DocumentId;

/// Minimum allowed split ratio for either child of a split container.
pub const MIN_SPLIT_RATIO: f32 = 0.15;
/// Maximum allowed split ratio for either child of a split container.
pub const MAX_SPLIT_RATIO: f32 = 0.85;
/// Default equal split ratio for newly created splits.
pub const DEFAULT_SPLIT_RATIO: f32 = 0.5;

/// Outer edge threshold (28% of width/height) used to detect split drop zones.
const DROP_EDGE_BAND: f32 = 0.28;

/// Strongly-typed identifier for an editor pane inside a [`SplitTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PaneId(u64);

impl PaneId {
    /// Creates a new pane identifier from a raw numeric value.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw numeric identifier.
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Orientation of a binary split container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitAxis {
    /// Splits top/bottom: two rows stacked vertically, separated by a horizontal divider (`flex_col`).
    Horizontal,
    /// Splits left/right: two columns side-by-side, separated by a vertical divider (`flex_row`).
    Vertical,
}

/// Drop target zone within an editor pane during drag-and-drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropZone {
    /// Drop directly into the target pane's tab bar without splitting.
    Center,
    /// Split the target pane vertically and place the dropped document on the left.
    Left,
    /// Split the target pane vertically and place the dropped document on the right.
    Right,
    /// Split the target pane horizontally and place the dropped document on top.
    Top,
    /// Split the target pane horizontally and place the dropped document on the bottom.
    Bottom,
}

/// Detects which [`DropZone`] a pointer position `(rel_x, rel_y)` falls into inside a pane of
/// dimensions `(width, height)`.
///
/// The outer 28% band on each edge picks the nearest edge (`Left`, `Right`, `Top`, `Bottom`),
/// preferring the edge closest to the pointer in corners; interior positions resolve to
/// [`DropZone::Center`].
pub fn detect_drop_zone(rel_x: f32, rel_y: f32, width: f32, height: f32) -> DropZone {
    if !width.is_finite()
        || !height.is_finite()
        || !rel_x.is_finite()
        || !rel_y.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return DropZone::Center;
    }

    let nx = (rel_x / width).clamp(0.0, 1.0);
    let ny = (rel_y / height).clamp(0.0, 1.0);

    let candidates = [
        (nx, DropZone::Left),
        (1.0 - nx, DropZone::Right),
        (ny, DropZone::Top),
        (1.0 - ny, DropZone::Bottom),
    ];

    let mut best_dist = DROP_EDGE_BAND;
    let mut best_zone = DropZone::Center;
    for (dist, zone) in candidates {
        if dist < best_dist {
            best_dist = dist;
            best_zone = zone;
        }
    }
    best_zone
}

/// A leaf editor pane holding an ordered list of open document tabs and an active document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorPane {
    /// Unique identifier of this pane.
    pub id: PaneId,
    /// Ordered open document tabs within this pane.
    pub tabs: Vec<DocumentId>,
    /// Browsed document that has not yet been edited.
    pub preview: Option<DocumentId>,
    /// Currently active document displayed in this pane, if any.
    pub active_doc: Option<DocumentId>,
}

impl EditorPane {
    /// Creates an empty editor pane with the given identifier.
    pub const fn new(id: PaneId) -> Self {
        Self {
            id,
            tabs: Vec::new(),
            preview: None,
            active_doc: None,
        }
    }

    /// Shows a browsed file as an ephemeral preview tab, returning the preview it displaced.
    ///
    /// The preview is rendered in the tab strip (typically italic) but is replaced by the next
    /// browsed file until [`Self::pin_preview`] keeps it permanently.
    ///
    /// Activating a document that is already a permanent tab dismisses any inactive preview and
    /// returns it, so switching back to an open file does not leave a stale italic tab behind.
    pub fn show_preview(&mut self, doc_id: DocumentId) -> Option<DocumentId> {
        self.active_doc = Some(doc_id);
        if self.preview == Some(doc_id) {
            return None;
        }
        if self.tabs.contains(&doc_id) {
            return self.preview.take();
        }
        self.preview.replace(doc_id)
    }

    /// Promotes a preview into a permanent tab (e.g. after the first edit or a double-click).
    pub fn pin_preview(&mut self, doc_id: DocumentId) -> bool {
        if self.preview != Some(doc_id) {
            return false;
        }
        self.preview = None;
        self.tabs.push(doc_id);
        true
    }

    /// Returns permanent tabs followed by the ephemeral preview, if any.
    pub fn visible_tabs(&self) -> impl Iterator<Item = DocumentId> + '_ {
        self.tabs.iter().copied().chain(self.preview)
    }

    /// Removes and returns the unedited preview if another document is currently active.
    pub fn take_inactive_preview(&mut self) -> Option<DocumentId> {
        let preview = self.preview?;
        if self.active_doc == Some(preview) {
            return None;
        }
        self.preview = None;
        Some(preview)
    }

    /// Opens `doc_id` in this pane (appending it if not already present) and makes it active.
    pub fn open_doc(&mut self, doc_id: DocumentId) {
        if !self.pin_preview(doc_id) && !self.tabs.contains(&doc_id) {
            self.tabs.push(doc_id);
        }
        self.active_doc = Some(doc_id);
    }

    /// Activates `doc_id` if it is already open in this pane, returning `true` on success.
    pub fn select_doc(&mut self, doc_id: DocumentId) -> bool {
        if self.contains(doc_id) {
            self.active_doc = Some(doc_id);
            true
        } else {
            false
        }
    }

    /// Closes `doc_id` in this pane and selects an adjacent tab if it was active.
    ///
    /// Returns `true` if `doc_id` was present and removed.
    pub fn close_doc(&mut self, doc_id: DocumentId) -> bool {
        if self.preview == Some(doc_id) {
            self.preview = None;
            if self.active_doc == Some(doc_id) {
                self.active_doc = self.tabs.last().copied();
            }
            return true;
        }
        let Some(pos) = self.tabs.iter().position(|id| *id == doc_id) else {
            return false;
        };
        self.tabs.remove(pos);

        if self.active_doc == Some(doc_id) {
            if self.tabs.is_empty() {
                self.active_doc = self.preview;
            } else {
                let next_idx = pos.min(self.tabs.len().saturating_sub(1));
                self.active_doc = self.tabs.get(next_idx).copied();
            }
        }
        true
    }

    /// Advances to the next tab in this pane, wrapping around.
    pub fn next_tab(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        let current = self
            .active_doc
            .and_then(|active| self.tabs.iter().position(|id| *id == active))
            .unwrap_or(self.tabs.len() - 1);
        let next_idx = (current + 1) % self.tabs.len();
        self.active_doc = self.tabs.get(next_idx).copied();
    }

    /// Moves to the previous tab in this pane, wrapping around.
    pub fn prev_tab(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        let current = self
            .active_doc
            .and_then(|active| self.tabs.iter().position(|id| *id == active))
            .unwrap_or(0);
        let prev_idx = if current == 0 {
            self.tabs.len().saturating_sub(1)
        } else {
            current.saturating_sub(1)
        };
        self.active_doc = self.tabs.get(prev_idx).copied();
    }

    /// Returns `true` if `doc_id` is open in this pane.
    pub fn contains(&self, doc_id: DocumentId) -> bool {
        self.preview == Some(doc_id) || self.tabs.contains(&doc_id)
    }

    /// Returns `true` if this pane has no open tabs.
    pub const fn is_empty(&self) -> bool {
        self.preview.is_none() && self.tabs.is_empty()
    }
}

/// Recursive binary tree node representing either a leaf [`EditorPane`] or a split container.
#[derive(Debug, Clone, PartialEq)]
pub enum SplitNode {
    /// A terminal editor pane containing tabs.
    Leaf(EditorPane),
    /// A binary split dividing space between `first` and `second` along `axis`.
    Split {
        /// Unique identifier for this split container (used for resize handle updates).
        id: u64,
        /// Orientation of the split (`Vertical` = left/right, `Horizontal` = top/bottom).
        axis: SplitAxis,
        /// Fraction of available space allocated to `first`, clamped to `0.15..=0.85`.
        ratio: f32,
        /// Left (for `Vertical`) or top (for `Horizontal`) child node.
        first: Box<Self>,
        /// Right (for `Vertical`) or bottom (for `Horizontal`) child node.
        second: Box<Self>,
    },
}

/// Manages a hierarchical split-pane layout tree and tracks the focused [`PaneId`].
#[derive(Debug, Clone, PartialEq)]
pub struct SplitTree {
    root: SplitNode,
    focused_pane: PaneId,
    next_pane_id: u64,
    next_split_id: u64,
}

impl Default for SplitTree {
    fn default() -> Self {
        Self::new()
    }
}

impl SplitTree {
    /// Creates a new layout tree with a single empty focused leaf pane (`PaneId(1)`).
    pub const fn new() -> Self {
        let initial_id = PaneId::new(1);
        Self {
            root: SplitNode::Leaf(EditorPane::new(initial_id)),
            focused_pane: initial_id,
            next_pane_id: 2,
            next_split_id: 1,
        }
    }

    /// Returns the root [`SplitNode`] of the layout tree.
    pub const fn root(&self) -> &SplitNode {
        &self.root
    }

    /// Returns the identifier of the currently focused pane.
    pub const fn focused_pane(&self) -> PaneId {
        self.focused_pane
    }

    /// Focuses `pane_id` if it exists in the tree, returning `true` on success.
    pub fn set_focused_pane(&mut self, pane_id: PaneId) -> bool {
        if self.pane(pane_id).is_some() {
            self.focused_pane = pane_id;
            true
        } else {
            false
        }
    }

    /// Looks up a pane by its [`PaneId`].
    pub fn pane(&self, pane_id: PaneId) -> Option<&EditorPane> {
        find_pane(&self.root, pane_id)
    }

    /// Looks up a mutable pane by its [`PaneId`].
    pub fn pane_mut(&mut self, pane_id: PaneId) -> Option<&mut EditorPane> {
        find_pane_mut(&mut self.root, pane_id)
    }

    /// Returns a reference to the currently focused [`EditorPane`].
    pub fn focused_pane_ref(&self) -> Option<&EditorPane> {
        self.pane(self.focused_pane)
    }

    /// Returns the active [`DocumentId`] in the focused pane, if any.
    pub fn active_document(&self) -> Option<DocumentId> {
        self.focused_pane_ref().and_then(|pane| pane.active_doc)
    }

    /// Returns the total number of leaf panes in the tree.
    pub fn pane_count(&self) -> usize {
        count_panes(&self.root)
    }

    /// Returns all leaf [`PaneId`]s in deterministic depth-first order.
    pub fn all_pane_ids(&self) -> Vec<PaneId> {
        let mut ids = Vec::new();
        collect_pane_ids(&self.root, &mut ids);
        ids
    }

    /// Opens `doc_id` in the currently focused pane.
    pub fn open_in_focused(&mut self, doc_id: DocumentId) {
        self.open_in_pane(self.focused_pane, doc_id);
    }

    /// Opens `doc_id` in `pane_id` if that pane exists.
    pub fn open_in_pane(&mut self, pane_id: PaneId, doc_id: DocumentId) {
        if let Some(pane) = self.pane_mut(pane_id) {
            pane.open_doc(doc_id);
        }
    }

    /// Drops `doc_id` onto `target_pane` at `zone`, optionally moving it out of `move_from`.
    ///
    /// Returns the [`PaneId`] where `doc_id` now resides (which also becomes focused).
    pub fn drop_document(
        &mut self,
        target_pane: PaneId,
        doc_id: DocumentId,
        zone: DropZone,
        move_from: Option<PaneId>,
    ) -> PaneId {
        let resolved_target = if self.pane(target_pane).is_some() {
            target_pane
        } else {
            self.focused_pane
        };

        if zone == DropZone::Center {
            self.open_in_pane(resolved_target, doc_id);
            self.focused_pane = resolved_target;
            if let Some(src) = move_from
                && src != resolved_target
            {
                let _ = self.close_doc_in_pane(src, doc_id);
                if self.pane(resolved_target).is_some() {
                    self.focused_pane = resolved_target;
                }
            }
            return resolved_target;
        }

        // Dropping a pane's only tab onto an edge of that same pane would leave an empty sibling,
        // so keep the tab in place as a clean no-op.
        if move_from == Some(resolved_target)
            && self
                .pane(resolved_target)
                .is_some_and(|pane| pane.tabs.len() + usize::from(pane.preview.is_some()) <= 1)
        {
            self.focused_pane = resolved_target;
            return resolved_target;
        }

        let (axis, new_first) = match zone {
            DropZone::Left => (SplitAxis::Vertical, true),
            DropZone::Right => (SplitAxis::Vertical, false),
            DropZone::Top => (SplitAxis::Horizontal, true),
            DropZone::Bottom => (SplitAxis::Horizontal, false),
            DropZone::Center => return resolved_target,
        };

        let new_pane_id = self.insert_split_pane(resolved_target, axis, doc_id, new_first);
        self.focused_pane = new_pane_id;

        if let Some(src) = move_from {
            let _ = self.close_doc_in_pane(src, doc_id);
            if self.pane(new_pane_id).is_some() {
                self.focused_pane = new_pane_id;
            }
        }

        new_pane_id
    }

    /// Splits `target_pane` along `axis`, creating a new pane containing `doc_id` on the second
    /// side (right for `Vertical`, bottom for `Horizontal`) and focusing the new pane.
    pub fn split_pane_with_doc(
        &mut self,
        target_pane: PaneId,
        axis: SplitAxis,
        doc_id: DocumentId,
    ) -> PaneId {
        let resolved_target = if self.pane(target_pane).is_some() {
            target_pane
        } else {
            self.focused_pane
        };
        let new_pane_id = self.insert_split_pane(resolved_target, axis, doc_id, false);
        self.focused_pane = new_pane_id;
        new_pane_id
    }

    /// Closes `doc_id` in `pane_id`, auto-collapsing `pane_id` if it becomes empty while other
    /// panes exist, and ensuring `focused_pane` remains valid.
    pub fn close_doc_in_pane(&mut self, pane_id: PaneId, doc_id: DocumentId) -> bool {
        let Some(pane) = self.pane_mut(pane_id) else {
            return false;
        };
        if !pane.close_doc(doc_id) {
            return false;
        }
        let became_empty = pane.is_empty();
        if became_empty && self.pane_count() > 1 {
            let _ = self.close_pane(pane_id);
        } else {
            self.ensure_valid_focus();
        }
        true
    }

    /// Removes `doc_id` from every pane in the tree, collapsing any panes that become empty while
    /// keeping at least one valid root pane and focus target.
    pub fn remove_doc_everywhere(&mut self, doc_id: DocumentId) {
        let mut emptied = Vec::new();
        remove_doc_recursive(&mut self.root, doc_id, &mut emptied);
        for pane_id in emptied {
            if self.pane_count() > 1 {
                let _ = self.close_pane(pane_id);
            }
        }
        self.ensure_valid_focus();
    }

    /// Returns `true` if `doc_id` is open in at least one pane.
    pub fn is_doc_open_anywhere(&self, doc_id: DocumentId) -> bool {
        has_doc(&self.root, doc_id)
    }

    /// Closes `pane_id` and collapses its parent split into its sibling, if more than one pane
    /// exists in the tree.
    pub fn close_pane(&mut self, pane_id: PaneId) -> bool {
        if self.pane_count() <= 1 || self.pane(pane_id).is_none() {
            return false;
        }
        let old_root = self.take_root();
        let (next_root, removed) = remove_leaf(old_root, pane_id);
        if let Some(node) = next_root {
            self.root = node;
        }
        self.ensure_valid_focus();
        removed
    }

    /// Updates the split ratio for the split container matching `split_id`, clamped to
    /// `0.15..=0.85`. Non-finite ratios fall back to [`DEFAULT_SPLIT_RATIO`].
    pub fn set_split_ratio(&mut self, split_id: u64, ratio: f32) -> bool {
        let clamped = if ratio.is_finite() {
            ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
        } else {
            DEFAULT_SPLIT_RATIO
        };
        update_split_ratio(&mut self.root, split_id, clamped)
    }

    const fn allocate_pane_id(&mut self) -> PaneId {
        let id = PaneId::new(self.next_pane_id);
        self.next_pane_id += 1;
        id
    }

    const fn allocate_split_id(&mut self) -> u64 {
        let id = self.next_split_id;
        self.next_split_id += 1;
        id
    }

    const fn take_root(&mut self) -> SplitNode {
        std::mem::replace(
            &mut self.root,
            SplitNode::Leaf(EditorPane::new(PaneId::new(0))),
        )
    }

    fn insert_split_pane(
        &mut self,
        target_pane: PaneId,
        axis: SplitAxis,
        doc_id: DocumentId,
        new_first: bool,
    ) -> PaneId {
        let new_pane_id = self.allocate_pane_id();
        let split_id = self.allocate_split_id();
        let mut new_pane = EditorPane::new(new_pane_id);
        new_pane.open_doc(doc_id);

        let old_root = self.take_root();
        let mut pending = Some(new_pane);
        self.root = split_leaf(
            old_root,
            target_pane,
            split_id,
            axis,
            &mut pending,
            new_first,
        );
        new_pane_id
    }

    fn ensure_valid_focus(&mut self) {
        if self.pane(self.focused_pane).is_none()
            && let Some(first_id) = first_pane_id(&self.root)
        {
            self.focused_pane = first_id;
        }
    }
}

fn find_pane(node: &SplitNode, pane_id: PaneId) -> Option<&EditorPane> {
    match node {
        SplitNode::Leaf(pane) => (pane.id == pane_id).then_some(pane),
        SplitNode::Split { first, second, .. } => {
            find_pane(first, pane_id).or_else(|| find_pane(second, pane_id))
        }
    }
}

fn find_pane_mut(node: &mut SplitNode, pane_id: PaneId) -> Option<&mut EditorPane> {
    match node {
        SplitNode::Leaf(pane) => (pane.id == pane_id).then_some(pane),
        SplitNode::Split { first, second, .. } => {
            find_pane_mut(first, pane_id).or_else(|| find_pane_mut(second, pane_id))
        }
    }
}

fn count_panes(node: &SplitNode) -> usize {
    match node {
        SplitNode::Leaf(_) => 1,
        SplitNode::Split { first, second, .. } => count_panes(first) + count_panes(second),
    }
}

fn collect_pane_ids(node: &SplitNode, out: &mut Vec<PaneId>) {
    match node {
        SplitNode::Leaf(pane) => out.push(pane.id),
        SplitNode::Split { first, second, .. } => {
            collect_pane_ids(first, out);
            collect_pane_ids(second, out);
        }
    }
}

fn first_pane_id(node: &SplitNode) -> Option<PaneId> {
    match node {
        SplitNode::Leaf(pane) => Some(pane.id),
        SplitNode::Split { first, second, .. } => {
            first_pane_id(first).or_else(|| first_pane_id(second))
        }
    }
}

fn has_doc(node: &SplitNode, doc_id: DocumentId) -> bool {
    match node {
        SplitNode::Leaf(pane) => pane.contains(doc_id),
        SplitNode::Split { first, second, .. } => has_doc(first, doc_id) || has_doc(second, doc_id),
    }
}

fn remove_doc_recursive(node: &mut SplitNode, doc_id: DocumentId, emptied: &mut Vec<PaneId>) {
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

fn split_leaf(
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

fn remove_leaf(node: SplitNode, target_pane: PaneId) -> (Option<SplitNode>, bool) {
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

fn update_split_ratio(node: &mut SplitNode, split_id: u64, ratio: f32) -> bool {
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

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{
        DEFAULT_SPLIT_RATIO, DropZone, EditorPane, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, PaneId,
        SplitAxis, SplitNode, SplitTree, detect_drop_zone,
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
    fn horizontal_and_vertical_splits_place_new_panes_on_expected_side()
    -> Result<(), Box<dyn Error>> {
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

        let p2 = tree.split_pane_with_doc(p1, SplitAxis::Vertical, d1);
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
        let _p2 = tree.split_pane_with_doc(p1, SplitAxis::Horizontal, d2);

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
}
