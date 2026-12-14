//! The workspace's PDF tabs: one [`PdfView`] entity per open PDF, the shared bitmap cache, and
//! the installed extension.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::paged_api::PagedDocumentTool;
use gpui_kit::{App, AppContext as _, Context, Entity, RenderImage, Subscription, Window};

use super::{BitmapCache, PdfView, PdfViewEvent};
use crate::workspace::CresoWorkspace;

thread_local! {
    /// Images released where no app context was at hand; dropped from the atlas on the next
    /// PDF or canvas editor render.
    static RETIRED: RefCell<Vec<Arc<RenderImage>>> = const { RefCell::new(Vec::new()) };
}

/// Removes images from every window's GPU atlas after the current update.
pub(crate) fn drop_images(images: Vec<Arc<RenderImage>>, cx: &mut App) {
    if images.is_empty() {
        return;
    }
    cx.defer(move |cx| {
        for image in images {
            cx.drop_image(image, None);
        }
    });
}

/// Keeps images for [`drop_retired`] (used from `Drop`).
pub(crate) fn retire_images(images: Vec<Arc<RenderImage>>) {
    if !images.is_empty() {
        RETIRED.with(|retired| retired.borrow_mut().extend(images));
    }
}

pub(crate) fn has_retired() -> bool {
    RETIRED.with(|retired| !retired.borrow().is_empty())
}

/// Drops retired images from the atlas.
pub(crate) fn drop_retired(cx: &mut App) {
    let images = RETIRED.with(|retired| std::mem::take(&mut *retired.borrow_mut()));
    drop_images(images, cx);
}

/// What the workspace knows about the PDF extension.
#[derive(Debug, Clone, Default)]
enum ToolState {
    /// The extension inventory has not loaded yet.
    #[default]
    Unknown,
    /// `None` when no enabled extension opens PDFs.
    Known(Option<PagedDocumentTool>),
}

/// Every PDF tab of a workspace window.
#[derive(Default)]
pub(crate) struct PdfTabs {
    views: HashMap<DocumentId, (Entity<PdfView>, Subscription)>,
    cache: BitmapCache,
    tool: ToolState,
}

impl PdfTabs {
    pub(crate) fn view(&self, doc_id: DocumentId) -> Option<&Entity<PdfView>> {
        self.views.get(&doc_id).map(|(view, _)| view)
    }

    /// The tab's view, created on first use. Creating it starts nothing.
    pub(crate) fn ensure(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        toolbar_at_bottom: bool,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Entity<PdfView> {
        if let Some((view, _)) = self.views.get(&doc_id) {
            return view.clone();
        }
        let cache = self.cache.clone();
        let tool = self.tool.clone();
        let view = cx.new(|cx| {
            let mut view = PdfView::new(doc_id, path, cache, toolbar_at_bottom, window, cx);
            if let ToolState::Known(tool) = tool {
                view.set_tool(tool, cx);
            }
            view
        });
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |workspace, _, event: &PdfViewEvent, window, cx| {
                workspace.on_pdf_event(doc_id, event.clone(), window, cx);
            },
        );
        self.views.insert(doc_id, (view.clone(), subscription));
        view
    }

    /// Forgets a tab; its view ends the extension process when it is released.
    pub(crate) fn remove(&mut self, doc_id: DocumentId) {
        self.views.remove(&doc_id);
    }

    pub(crate) fn clear(&mut self) {
        self.views.clear();
    }

    /// Updates the installed PDF extension in every tab.
    pub(crate) fn set_tool(&mut self, tool: Option<&PagedDocumentTool>, cx: &mut App) {
        if matches!((&self.tool, tool), (ToolState::Known(None), None)) {
            return;
        }
        self.tool = ToolState::Known(tool.cloned());
        for (view, _) in self.views.values() {
            let tool = tool.cloned();
            view.update(cx, |view, cx| view.set_tool(tool, cx));
        }
    }

    pub(crate) fn set_toolbar_at_bottom(&self, at_bottom: bool, cx: &mut App) {
        for (view, _) in self.views.values() {
            view.update(cx, |view, cx| view.set_toolbar_at_bottom(at_bottom, cx));
        }
    }
}

impl Drop for PdfView {
    fn drop(&mut self) {
        if let Some(backend) = self.backend.take() {
            // `close` waits up to two seconds for the process; keep that off the UI thread.
            std::thread::spawn(move || backend.close());
        }
        retire_images(self.cache.remove_session(self.session));
    }
}
