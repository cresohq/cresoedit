//! The workspace's video tabs: one [`VideoView`] entity per open video.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_kit::{App, AppContext as _, Entity, RenderImage};

use super::VideoView;

thread_local! {
    /// Frames of released views (`Drop` has no app context); dropped from the atlas on the
    /// next workspace or video draw.
    static RETIRED: RefCell<Vec<Arc<RenderImage>>> = const { RefCell::new(Vec::new()) };
}

/// Removes `image` from every window's GPU atlas after the current update.
pub(super) fn drop_image(image: Arc<RenderImage>, cx: &mut App) {
    cx.defer(move |cx| cx.drop_image(image, None));
}

/// Keeps `image` for [`drop_retired`] (used from `Drop`).
pub(super) fn retire_image(image: Arc<RenderImage>) {
    RETIRED.with(|retired| retired.borrow_mut().push(image));
}

/// Drops retired frames from the atlas.
fn drop_retired(cx: &mut App) {
    let images = RETIRED.with(|retired| std::mem::take(&mut *retired.borrow_mut()));
    for image in images {
        drop_image(image, cx);
    }
}

fn has_retired() -> bool {
    RETIRED.with(|retired| !retired.borrow().is_empty())
}

/// Drops the frames of closed tabs from the atlas after this update (cheap when there are
/// none; the workspace calls it on every draw).
pub(crate) fn release_retired(cx: &mut App) {
    if has_retired() {
        cx.defer(drop_retired);
    }
}

/// Every video tab of a workspace window.
#[derive(Default)]
pub(crate) struct VideoTabs {
    views: HashMap<DocumentId, Entity<VideoView>>,
}

impl VideoTabs {
    pub(crate) fn view(&self, doc_id: DocumentId) -> Option<&Entity<VideoView>> {
        self.views.get(&doc_id)
    }

    /// The tab's view, created on first use. Creating it starts nothing.
    pub(crate) fn ensure(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        autoplay: bool,
        cx: &mut App,
    ) -> Entity<VideoView> {
        self.views
            .entry(doc_id)
            .or_insert_with(|| cx.new(|cx| VideoView::new(path, autoplay, cx)))
            .clone()
    }

    /// Forgets a tab; its player stops and its last frame is retired when the view is
    /// released.
    pub(crate) fn remove(&mut self, doc_id: DocumentId) {
        self.views.remove(&doc_id);
    }

    pub(crate) fn clear(&mut self) {
        self.views.clear();
    }

    /// Applies the autoplay setting to tabs that have not started yet.
    pub(crate) fn set_autoplay(&self, autoplay: bool, cx: &mut App) {
        for view in self.views.values() {
            view.update(cx, |view, _| view.set_autoplay(autoplay));
        }
    }
}
