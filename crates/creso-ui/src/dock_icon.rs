//! Shows the app icon picked in the settings outside the app: in the macOS Dock while
//! CresoEdit runs, and in the Linux launcher and taskbar (see
//! [`creso_core::app_icon::launcher`]).

use crate::app_icons::AppIconAsset;
use gpui_kit::App;

/// Shows `icon` outside the app (on Linux the installed icon for the default icon).
///
/// Runs on every theme change, so it returns right away when the icon is the one already shown.
pub(crate) fn apply(icon: Option<&AppIconAsset>, cx: &App) {
    let Some(icon) = icon else {
        return;
    };
    if is_shown(icon) {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = cx;
        if macos::show(icon) {
            remember(icon);
        }
    }
    #[cfg(target_os = "linux")]
    {
        remember(icon);
        linux::show(icon, cx);
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = cx;
    }
}

static SHOWN: std::sync::Mutex<Option<gpui_kit::SharedString>> = std::sync::Mutex::new(None);

fn is_shown(icon: &AppIconAsset) -> bool {
    SHOWN
        .lock()
        .map_or(true, |shown| shown.as_ref() == Some(&icon.id))
}

#[cfg_attr(
    not(any(target_os = "macos", target_os = "linux")),
    expect(
        dead_code,
        reason = "only macOS and Linux show the icon outside the app"
    )
)]
fn remember(icon: &AppIconAsset) {
    if let Ok(mut shown) = SHOWN.lock() {
        *shown = Some(icon.id.clone());
    }
}

#[cfg(target_os = "linux")]
fn forget() {
    if let Ok(mut shown) = SHOWN.lock() {
        *shown = None;
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::AppIconAsset;
    use creso_core::app_icon::is_bundled;
    use creso_core::app_icon::launcher::{self, LauncherDirs, LauncherIcon};
    use gpui_kit::App;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Newest request; an older one that has not started yet is dropped.
    static LATEST: AtomicU64 = AtomicU64::new(0);

    /// Points the desktop entry at the icon off the UI thread.
    pub(super) fn show(icon: &AppIconAsset, cx: &App) {
        let id = icon.id.clone();
        let path = icon.path.clone();
        let request = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
        cx.background_executor()
            .spawn(async move {
                if LATEST.load(Ordering::SeqCst) != request {
                    return;
                }
                let Some(dirs) = LauncherDirs::from_env() else {
                    return;
                };
                let Some(image) = crate::app_icons::bytes(&path) else {
                    tracing::warn!(icon = %id, "app icon: image is not embedded");
                    return;
                };
                let icon = if is_bundled(&id) {
                    LauncherIcon::Default {
                        id: &id,
                        image: &image,
                    }
                } else {
                    LauncherIcon::Custom {
                        id: &id,
                        image: &image,
                    }
                };
                match launcher::apply(crate::window_chrome::LINUX_APP_ID, icon, &dirs) {
                    Ok(0) => {}
                    Ok(changed) => {
                        tracing::info!(icon = %id, changed, "app icon: launcher entry updated");
                    }
                    Err(error) => {
                        tracing::warn!(icon = %id, %error, "app icon: launcher entry not updated");
                        // Try again on the next theme change or start.
                        super::forget();
                    }
                }
            })
            .detach();
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::AppIconAsset;

    /// Puts `icon` into the Dock tile; `false` when it could not be shown.
    pub(super) fn show(icon: &AppIconAsset) -> bool {
        use objc2::{AnyThread, MainThreadMarker};
        use objc2_app_kit::{NSApplication, NSImage, NSImageScaling, NSImageView, NSView};
        use objc2_foundation::{NSData, NSPoint, NSRect};

        let Some(mtm) = MainThreadMarker::new() else {
            tracing::warn!("app icon: Dock tile can only change on the main thread");
            return false;
        };
        // The default icon is drawn too instead of falling back to the bundle icon: after an
        // in-place update the Dock keeps showing the previous version's cached bundle icon.
        let tile = NSApplication::sharedApplication(mtm).dockTile();
        let Some(bytes) = crate::app_icons::bytes(&icon.path) else {
            tracing::warn!(icon = %icon.id, "app icon: image is not embedded");
            return false;
        };
        let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&bytes))
        else {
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
}
