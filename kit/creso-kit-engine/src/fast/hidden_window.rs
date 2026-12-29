//! Giving back the graphics memory of a window nobody sees.
//!
//! A window that is minimized, fully covered or on another workspace keeps its images, a few
//! times its size, though it draws nothing. Once it was hidden for [`RELEASE_AFTER`], the
//! platform releases them (`PlatformWindow::release_hidden`) and makes them again with the
//! first frame after it is shown. One timer runs from hiding to releasing, none otherwise.
//! On macOS and Windows the platform releases nothing yet.

use std::time::Duration;

use crate::{App, Task, Window};

/// How long a window is hidden before it gives its images back: longer than somebody looks at
/// another workspace in passing.
const RELEASE_AFTER: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct HiddenWindow {
    release: Option<Task<()>>,
}

/// Notes that the window was hidden or shown.
pub(crate) fn changed(window: &mut Window, cx: &App) {
    // Shown again: the timer goes.
    window.fast_layers.hidden.release = None;
    if window.is_visible() {
        return;
    }
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(RELEASE_AFTER).await;
        // Fails when the window is closed, whose memory is gone then.
        cx.update(|window, _| window.platform_window.release_hidden())
            .ok();
    });
    window.fast_layers.hidden.release = Some(task);
}
