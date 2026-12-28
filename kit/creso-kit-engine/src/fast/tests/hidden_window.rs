//! A window gives its images back once it was hidden for a while, and only then.

use std::time::Duration;

use crate::{Empty, TestAppContext, WindowVisibility};

#[crate::test]
fn images_go_only_when_the_window_stays_hidden(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Empty).into();
    let platform = cx.test_window(window);
    let releases = |cx: &TestAppContext, seconds| {
        cx.executor().advance_clock(Duration::from_secs(seconds));
        cx.run_until_parked();
        cx.test_window(window).0.lock().hidden_releases
    };

    platform.simulate_visibility_change(WindowVisibility::Hidden);
    assert_eq!(releases(cx, 2), 0, "hidden just now");
    platform.simulate_visibility_change(WindowVisibility::Visible);
    assert_eq!(releases(cx, 60), 0, "shown in time");
    platform.simulate_visibility_change(WindowVisibility::Hidden);
    assert_eq!(releases(cx, 6), 1, "hidden for a while");
    assert_eq!(releases(cx, 60), 1, "once");
}
