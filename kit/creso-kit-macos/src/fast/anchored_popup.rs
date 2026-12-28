// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! AppKit helpers of the popups shown outside their window
//! (`fast::popup_host`): notification observers, where a press lands, and
//! screen coordinates with y growing downwards.

#[path = "anchored_popup_placement.rs"]
pub(crate) mod placement;

use std::ptr;

use block2::RcBlock;
use gpui::{Bounds, Pixels, size};
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUInteger};

use crate::window::{get_window_state, is_gpui_window};
use placement::ScreenArea;

fn px_f64(value: f64) -> Pixels {
    gpui::px(value as f32)
}

/// A notification observer, removed when dropped.
pub(crate) struct Observer(Retained<AnyObject>);

impl Drop for Observer {
    fn drop(&mut self) {
        unsafe {
            let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center, removeObserver: &*self.0];
        }
    }
}

pub(crate) unsafe fn observe(
    name: &str,
    object: *mut AnyObject,
    handler: impl Fn() + 'static,
) -> Observer {
    unsafe {
        let block = RcBlock::new(move |_notification: *mut AnyObject| handler());
        let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        let name = NSString::from_str(name);
        let observer: Retained<AnyObject> = msg_send![
            center,
            addObserverForName: &*name,
            object: object,
            queue: ptr::null_mut::<AnyObject>(),
            usingBlock: &*block
        ];
        Observer(observer)
    }
}

/// Whether a mouse press in this application lands on content GPUI draws,
/// and so reaches GPUI, rather than on a part of a window it does not draw
/// (a native title bar, its buttons) or on a window that is not GPUI's.
pub(crate) unsafe fn press_reaches_gpui(event: *mut AnyObject) -> bool {
    unsafe {
        let window: *mut AnyObject = msg_send![event, window];
        if window.is_null() || !is_gpui_window(window) {
            return false;
        }
        let gpui_view = get_window_state(&*window).lock().native_view.as_ptr();
        let content_view: *mut AnyObject = msg_send![window, contentView];
        let frame_view: *mut AnyObject = msg_send![content_view, superview];
        let root = if frame_view.is_null() {
            content_view
        } else {
            frame_view
        };
        let location: NSPoint = msg_send![event, locationInWindow];
        let hit: *mut AnyObject = msg_send![root, hitTest: location];
        if hit.is_null() {
            return false;
        }
        let reaches: Bool = msg_send![hit, isDescendantOf: gpui_view];
        reaches.as_bool()
    }
}

/// A rectangle in the parent's GPUI coordinates, in screen coordinates with
/// y growing downwards (Cocoa's y negated).
pub(crate) unsafe fn parent_rect_in_screen(
    parent: *mut AnyObject,
    rect: Bounds<Pixels>,
) -> Bounds<Pixels> {
    unsafe {
        let view = get_window_state(&*parent).lock().native_view.as_ptr();
        let view_bounds: NSRect = msg_send![view, bounds];
        let in_window: NSRect =
            msg_send![view, convertRect: view_bounds, toView: ptr::null_mut::<AnyObject>()];
        let on_screen: NSRect = msg_send![parent, convertRectToScreen: in_window];
        let view_top_left = from_cocoa(on_screen).origin;
        Bounds::new(view_top_left + rect.origin, rect.size)
    }
}

/// Every screen's area, and which of them shows `window`.
pub(crate) unsafe fn screen_areas(window: *mut AnyObject) -> (Vec<ScreenArea>, Option<usize>) {
    unsafe {
        let window_screen: *mut AnyObject = msg_send![window, screen];
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let count: NSUInteger = msg_send![screens, count];
        let mut window_screen_index = None;
        let areas = (0..count)
            .map(|index| {
                let screen: *mut AnyObject = msg_send![screens, objectAtIndex: index];
                if screen == window_screen {
                    window_screen_index = Some(index);
                }
                let frame: NSRect = msg_send![screen, frame];
                let visible: NSRect = msg_send![screen, visibleFrame];
                ScreenArea {
                    frame: from_cocoa(frame),
                    visible: from_cocoa(visible),
                }
            })
            .collect();
        (areas, window_screen_index)
    }
}

fn from_cocoa(rect: NSRect) -> Bounds<Pixels> {
    Bounds::new(
        gpui::point(
            px_f64(rect.origin.x),
            px_f64(-(rect.origin.y + rect.size.height)),
        ),
        size(px_f64(rect.size.width), px_f64(rect.size.height)),
    )
}

pub(crate) fn to_cocoa(bounds: Bounds<Pixels>) -> NSRect {
    let x = f64::from(bounds.origin.x.as_f32());
    let top = f64::from(bounds.origin.y.as_f32());
    let width = f64::from(bounds.size.width.as_f32());
    let height = f64::from(bounds.size.height.as_f32());
    NSRect::new(NSPoint::new(x, -(top + height)), NSSize::new(width, height))
}
