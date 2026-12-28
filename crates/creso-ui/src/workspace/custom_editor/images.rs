//! Tile images of canvas editor tabs and their removal from the GPU atlas.

use std::cell::RefCell;
use std::sync::Arc;

use creso_kit::{App, RenderImage};

thread_local! {
    /// Images released where no app context was at hand; dropped from the atlas on the next
    /// canvas editor render.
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

/// Whether [`retire_images`] kept images that [`drop_retired`] has not removed yet.
pub(crate) fn has_retired() -> bool {
    RETIRED.with(|retired| !retired.borrow().is_empty())
}

/// Drops retired images from the atlas.
pub(crate) fn drop_retired(cx: &mut App) {
    let images = RETIRED.with(|retired| std::mem::take(&mut *retired.borrow_mut()));
    drop_images(images, cx);
}
