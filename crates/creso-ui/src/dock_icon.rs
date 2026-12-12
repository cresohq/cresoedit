//! Shows the app icon picked in the settings in the macOS Dock while CresoEdit runs.
//!
//! The bundle keeps its own icon (Finder, Launchpad, the Dock while CresoEdit is closed);
//! only the running app's Dock tile changes. Elsewhere this does nothing.

use crate::app_icons::AppIconAsset;

/// Draws `icon` in the Dock tile, or restores the bundle icon for the default icon.
///
/// Runs on every theme change, so it returns right away when the icon is the one already shown.
#[cfg(target_os = "macos")]
pub(crate) fn apply(icon: Option<&AppIconAsset>) {
    use std::sync::Mutex;

    static SHOWN: Mutex<Option<gpui_kit::SharedString>> = Mutex::new(None);

    let Some(icon) = icon else {
        return;
    };
    let Ok(mut shown) = SHOWN.lock() else {
        return;
    };
    if shown.as_ref() == Some(&icon.id) {
        return;
    }
    if show(icon) {
        *shown = Some(icon.id.clone());
    }
}

/// Puts `icon` into the Dock tile; `false` when it could not be shown.
#[cfg(target_os = "macos")]
fn show(icon: &AppIconAsset) -> bool {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage, NSImageScaling, NSImageView, NSView};
    use objc2_foundation::{NSData, NSPoint, NSRect};

    let Some(mtm) = MainThreadMarker::new() else {
        tracing::warn!("app icon: Dock tile can only change on the main thread");
        return false;
    };
    let tile = NSApplication::sharedApplication(mtm).dockTile();
    if creso_core::app_icon::is_bundled(&icon.id) {
        tile.setContentView(None);
        tile.display();
        return true;
    }
    let Some(bytes) = crate::app_icons::bytes(&icon.path) else {
        tracing::warn!(icon = %icon.id, "app icon: image is not embedded");
        return false;
    };
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&bytes)) else {
        tracing::warn!(icon = %icon.id, "app icon: image could not be decoded");
        return false;
    };
    let image_view = NSImageView::imageViewWithImage(&image, mtm);
    image_view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    image_view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), tile.size()));
    let view: &NSView = &image_view;
    tile.setContentView(Some(view));
    tile.display();
    true
}

/// The Dock tile only exists on macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) const fn apply(_icon: Option<&AppIconAsset>) {}
