//! The workspace's table views: one [`TableView`] per open CSV or TSV tab while the Creso
//! Tables extension is on, and which tabs the user switched to text.

use std::collections::{HashMap, HashSet};

use creso_core::DocumentId;
use gpui_kit::{Entity, Subscription};

use super::TableView;

/// Every table view of a workspace window.
#[derive(Default)]
pub(crate) struct TableTabs {
    views: HashMap<DocumentId, (Entity<TableView>, Subscription)>,
    /// Tabs showing their text editor instead of the grid.
    text_mode: HashSet<DocumentId>,
    /// Whether the extension is installed and enabled.
    enabled: bool,
}

impl TableTabs {
    pub(crate) fn view(&self, doc_id: DocumentId) -> Option<&Entity<TableView>> {
        self.views.get(&doc_id).map(|(view, _)| view)
    }

    /// The view of a tab that shows its grid (not text mode).
    pub(crate) fn grid(&self, doc_id: DocumentId) -> Option<&Entity<TableView>> {
        if self.text_mode.contains(&doc_id) {
            return None;
        }
        self.view(doc_id)
    }

    pub(crate) const fn enabled(&self) -> bool {
        self.enabled
    }

    /// Records whether the extension is on; `true` when that changed.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> bool {
        let changed = self.enabled != enabled;
        self.enabled = enabled;
        if changed && !enabled {
            self.views.clear();
        }
        changed
    }

    pub(crate) fn is_text_mode(&self, doc_id: DocumentId) -> bool {
        self.text_mode.contains(&doc_id)
    }

    pub(crate) fn set_text_mode(&mut self, doc_id: DocumentId, text: bool) {
        if text {
            self.text_mode.insert(doc_id);
        } else {
            self.text_mode.remove(&doc_id);
        }
    }

    pub(crate) fn insert(
        &mut self,
        doc_id: DocumentId,
        view: Entity<TableView>,
        subscription: Subscription,
    ) {
        self.views.insert(doc_id, (view, subscription));
    }

    /// Forgets a closed tab.
    pub(crate) fn remove(&mut self, doc_id: DocumentId) {
        self.views.remove(&doc_id);
        self.text_mode.remove(&doc_id);
    }

    pub(crate) fn clear(&mut self) {
        self.views.clear();
        self.text_mode.clear();
    }
}
