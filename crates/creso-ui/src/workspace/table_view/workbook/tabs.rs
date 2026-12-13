//! The workspace's workbook tabs: one [`WorkbookView`] per open workbook.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_core::DocumentId;
use gpui_kit::{AppContext as _, Context, Entity, Subscription, Window};

use super::{WorkbookView, WorkbookViewEvent};
use crate::workspace::CresoWorkspace;

/// Every workbook tab of a workspace window.
#[derive(Default)]
pub(crate) struct WorkbookTabs {
    views: HashMap<DocumentId, (Entity<WorkbookView>, Subscription)>,
}

impl WorkbookTabs {
    pub(crate) fn view(&self, doc_id: DocumentId) -> Option<&Entity<WorkbookView>> {
        self.views.get(&doc_id).map(|(view, _)| view)
    }

    /// The tab's view, created on first use. Creating it reads nothing.
    pub(crate) fn ensure(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Entity<WorkbookView> {
        if let Some((view, _)) = self.views.get(&doc_id) {
            return view.clone();
        }
        let view = cx.new(|cx| WorkbookView::new(doc_id, path, cx));
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |workspace, _, event: &WorkbookViewEvent, window, cx| {
                super::workspace::on_event(workspace, doc_id, event.clone(), window, cx);
            },
        );
        self.views.insert(doc_id, (view.clone(), subscription));
        view
    }

    /// Forgets a closed tab; its workbook goes with the view.
    pub(crate) fn remove(&mut self, doc_id: DocumentId) {
        self.views.remove(&doc_id);
    }

    pub(crate) fn clear(&mut self) {
        self.views.clear();
    }
}
