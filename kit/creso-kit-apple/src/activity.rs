//! Activities the system is told about, so it does not slow the process down meanwhile.

use gpui::ActivityGuard;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSObjectProtocol, NSProcessInfo, NSString};

/// Keeps App Nap from slowing down this process until the guard is dropped. The computer may
/// still go to sleep. `reason` shows up in the system's diagnostics.
pub fn prevent_app_nap(reason: &str) -> ActivityGuard {
    let activity = Activity::begin(
        reason,
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
    );
    ActivityGuard::new(move || drop(activity))
}

struct Activity(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: the token is opaque, and NSProcessInfo may begin and end activities on any thread.
unsafe impl Send for Activity {}

impl Activity {
    fn begin(reason: &str, options: NSActivityOptions) -> Self {
        Self(
            NSProcessInfo::processInfo()
                .beginActivityWithOptions_reason(options, &NSString::from_str(reason)),
        )
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: the token came from `beginActivityWithOptions:reason:` and is ended once.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}
