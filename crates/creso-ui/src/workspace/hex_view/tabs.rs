//! The workspace's hex tabs: one [`HexView`] entity per open hex document, and whether the
//! Hex Editor extension is on.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_core::DocumentId;
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Window};

use super::{HexView, HexViewEvent};
use crate::workspace::CresoWorkspace;

/// Every hex tab of a workspace window.
#[derive(Default)]
pub(crate) struct HexTabs {
    views: HashMap<DocumentId, (Entity<HexView>, Subscription)>,
    /// Whether the extension is installed and enabled; `None` until the inventory loaded.
    enabled: Option<bool>,
}

impl HexTabs {
    pub(crate) fn view(&self, doc_id: DocumentId) -> Option<&Entity<HexView>> {
        self.views.get(&doc_id).map(|(view, _)| view)
    }

    /// Whether the extension is on (`None` while unknown).
    pub(crate) const fn enabled(&self) -> Option<bool> {
        self.enabled
    }

    /// The tab's view, created on first use. Creating it reads nothing.
    pub(crate) fn ensure(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Entity<HexView> {
        if let Some((view, _)) = self.views.get(&doc_id) {
            return view.clone();
        }
        let enabled = self.enabled;
        let view = cx.new(|cx| HexView::new(doc_id, path, enabled, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |workspace, _, event: &HexViewEvent, window, cx| {
                super::workspace::on_event(workspace, doc_id, event.clone(), window, cx);
            },
        );
        self.views.insert(doc_id, (view.clone(), subscription));
        view
    }

    /// Forgets a tab; its buffer and file handle go with the view.
    pub(crate) fn remove(&mut self, doc_id: DocumentId) {
        self.views.remove(&doc_id);
    }

    pub(crate) fn clear(&mut self) {
        self.views.clear();
    }

    /// Hands the extension's state to every tab.
    pub(crate) fn set_enabled(&mut self, enabled: bool, cx: &mut App) {
        if self.enabled == Some(enabled) {
            return;
        }
        self.enabled = Some(enabled);
        for (view, _) in self.views.values() {
            view.update(cx, |view, cx| view.set_enabled(enabled, cx));
        }
    }
}
