//! Gives freed memory back to the system once work that needed a lot of it is over.
//!
//! Only Linux needs this: glibc keeps freed memory for each thread that allocated. Whoever ends
//! such work calls [`release_soon`]. Nothing runs without a call.

use std::time::Duration;

use creso_kit::{App, BorrowAppContext, Global};

/// How long nobody may ask for a release before it happens: work often ends in several steps,
/// and what follows it right away should find its memory in place.
const REST: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Releases {
    /// Counts the calls, so the waiting task notices new ones.
    asked: u64,
    /// Whether a task waits already.
    waiting: bool,
}

impl Global for Releases {}

impl Releases {
    /// Notes a call. Returns whether the caller has to start the waiting task.
    const fn ask(&mut self) -> bool {
        self.asked = self.asked.wrapping_add(1);
        !std::mem::replace(&mut self.waiting, true)
    }

    /// Whether nobody asked again after `seen` calls, which ends the wait.
    const fn rested_since(&mut self, seen: u64) -> bool {
        self.waiting = self.asked != seen;
        !self.waiting
    }
}

/// Gives freed memory back in the background, shortly after the last of several calls.
pub(crate) fn release_soon(cx: &mut App) {
    if CAN_RELEASE {
        release_after_rest(release_unused, cx);
    }
}

fn release_after_rest(release: fn(), cx: &mut App) {
    if !cx.default_global::<Releases>().ask() {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            let seen = cx.update(|cx| cx.global::<Releases>().asked);
            cx.background_executor().timer(REST).await;
            if cx.update(|cx| cx.update_global::<Releases, _>(|all, _| all.rested_since(seen))) {
                break;
            }
        }
        // Not on the UI thread: after a lot was freed it takes longer than a frame.
        cx.background_executor()
            .spawn(async move { release() })
            .await;
    })
    .detach();
}

#[cfg(target_os = "linux")]
use creso_kit_linux::memory::CAN_RELEASE;
#[cfg(target_os = "linux")]
pub use creso_kit_linux::memory::release_unused;

#[cfg(not(target_os = "linux"))]
const CAN_RELEASE: bool = false;

/// Only Linux has something to give back.
#[cfg(not(target_os = "linux"))]
pub const fn release_unused() {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use creso_kit::TestAppContext;

    use super::*;

    static RELEASED: AtomicUsize = AtomicUsize::new(0);

    fn count() {
        RELEASED.fetch_add(1, Ordering::Relaxed);
    }

    #[creso_kit::test]
    fn releases_once_after_the_last_of_several_calls(cx: &mut TestAppContext) {
        let ask = |cx: &mut TestAppContext| cx.update(|cx| release_after_rest(count, cx));
        let pass = |cx: &mut TestAppContext, time| {
            cx.executor().advance_clock(time);
            cx.run_until_parked();
            RELEASED.load(Ordering::Relaxed)
        };
        ask(cx);
        ask(cx);
        assert_eq!(pass(cx, REST / 2), 0);
        // A call during the wait starts it again.
        ask(cx);
        assert_eq!(pass(cx, REST / 2), 0);
        assert_eq!(pass(cx, REST), 1);
        // Then nothing is left running until the next call.
        assert_eq!(pass(cx, REST * 10), 1);
        ask(cx);
        assert_eq!(pass(cx, REST), 2);
    }
}
