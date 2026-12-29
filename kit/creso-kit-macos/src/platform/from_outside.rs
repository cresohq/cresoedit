//! What the user asks of a running application outside of it, such as from its Dock icon.

use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{class, msg_send};
use objc2_foundation::NSUInteger;

use super::get_mac_platform;

pub(super) extern "C-unwind" fn should_handle_reopen(
    this: &AnyObject,
    _: Sel,
    _: *mut AnyObject,
    has_open_windows: Bool,
) -> Bool {
    if !has_open_windows.as_bool() {
        let platform = unsafe { get_mac_platform(this) };
        let mut lock = platform.0.lock();
        if let Some(mut callback) = lock.reopen.take() {
            drop(lock);
            callback();
            platform.0.lock().reopen.get_or_insert(callback);
        }
    }
    Bool::YES
}

/// Whether another program asks this one to quit, such as the Dock, and not because the user logs
/// out or the computer shuts down.
fn is_asked_to_quit() -> bool {
    const QUIT: u32 = u32::from_be_bytes(*b"quit");
    const REASON: u32 = u32::from_be_bytes(*b"why?");
    // SAFETY: these methods exist with these types, and nothing is sent to a null object.
    unsafe {
        let manager: *mut AnyObject =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        if manager.is_null() {
            return false;
        }
        let event: *mut AnyObject = msg_send![manager, currentAppleEvent];
        if event.is_null() {
            return false;
        }
        let id: u32 = msg_send![event, eventID];
        let reason: *mut AnyObject = msg_send![event, attributeDescriptorForKeyword: REASON];
        let has_reason = !reason.is_null() && {
            let reason: u32 = msg_send![reason, enumCodeValue];
            reason != 0
        };
        id == QUIT && !has_reason
    }
}

pub(super) extern "C-unwind" fn should_terminate(
    this: &AnyObject,
    _: Sel,
    _: *mut AnyObject,
) -> NSUInteger {
    const TERMINATE_CANCEL: NSUInteger = 0;
    const TERMINATE_NOW: NSUInteger = 1;
    if !is_asked_to_quit() {
        return TERMINATE_NOW;
    }
    let platform = unsafe { get_mac_platform(this) };
    let mut lock = platform.0.lock();
    let Some(mut callback) = lock.quit_request.take() else {
        return TERMINATE_NOW;
    };
    drop(lock);
    let quits = callback();
    platform.0.lock().quit_request.get_or_insert(callback);
    if quits {
        TERMINATE_NOW
    } else {
        TERMINATE_CANCEL
    }
}

pub(super) extern "C-unwind" fn will_terminate(this: &AnyObject, _: Sel, _: *mut AnyObject) {
    let platform = unsafe { get_mac_platform(this) };
    let mut lock = platform.0.lock();
    if let Some(mut callback) = lock.quit.take() {
        drop(lock);
        callback();
        platform.0.lock().quit.get_or_insert(callback);
    }
}
