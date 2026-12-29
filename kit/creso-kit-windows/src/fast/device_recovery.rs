// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The window side of `gpui_renderer_d3d11::fast::device_recovery`: a resize that failed without losing
//! the device asks for a frame to retry it, and a window whose renderer failed to rebuild on
//! recovered devices waits for the session's device monitor to recreate them again.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{DevicePixels, DisplayFailure, ForegroundExecutor, Size};
use gpui_util::ResultExt as _;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::graphics::GraphicsSession;
use crate::{WM_GPUI_GPU_DEVICE_LOST, WindowsWindowInner};

/// How long the VSync worker waits after it could not make new devices.
const RETRY_INTERVAL: Duration = Duration::from_secs(2);

/// The failed attempts of the VSync worker, about ten seconds, after which the application is
/// told.
const TELL_AFTER: u32 = 4;

type FailureCallback = Box<dyn FnMut(DisplayFailure)>;

thread_local! {
    /// The application's callback, on the thread its windows live on.
    static ON_FAILURE: RefCell<Option<FailureCallback>> = const { RefCell::new(None) };
}

/// Forwarded to by `WindowsPlatform::on_display_failure`.
pub(crate) fn on_failure(callback: FailureCallback) {
    ON_FAILURE.set(Some(callback));
}

/// Runs the application's callback once no window is updating.
fn tell(reason: String, executor: &ForegroundExecutor) {
    executor
        .spawn(async move {
            // Not borrowed while it runs: it may replace itself.
            if let Some(mut callback) = ON_FAILURE.take() {
                callback(DisplayFailure::Drawing(reason));
                ON_FAILURE.with_borrow_mut(|slot| {
                    slot.get_or_insert(callback);
                });
            }
        })
        .detach();
}

/// Runs the session's device monitor on the VSync worker, again and again while it cannot make
/// new devices. `platform` is the window that gets the platform's messages.
pub(crate) fn watch_devices(
    mut monitor: impl FnMut() -> anyhow::Result<()>,
    stop: &AtomicBool,
    platform: HWND,
    validation_number: usize,
) {
    let mut failed = 0;
    while let Err(error) = monitor() {
        failed += 1;
        if failed == 1 {
            log::error!(
                "No new graphics device after the old one was lost, trying again: {error:#}"
            );
        }
        if failed == TELL_AFTER {
            let (number, no_session) = (WPARAM(validation_number), LPARAM(0));
            unsafe { PostMessageW(Some(platform), WM_GPUI_GPU_DEVICE_LOST, number, no_session) }
                .log_err();
        }
        if stop.load(Ordering::Acquire) {
            return;
        }
        std::thread::sleep(RETRY_INTERVAL);
    }
}

/// The recovered session a `WM_GPUI_GPU_DEVICE_LOST` message brings. Without one, it is
/// [`watch_devices`] telling that there is none.
///
/// # Safety
/// `lparam` must be zero or point to a session that lives as long as the message is handled.
pub(crate) unsafe fn session_of<'a>(
    lparam: LPARAM,
    executor: &ForegroundExecutor,
) -> Option<&'a GraphicsSession> {
    let session = unsafe { (lparam.0 as *const GraphicsSession).as_ref() };
    if session.is_none() {
        tell("no graphics device can be used".to_owned(), executor);
    }
    session
}

/// Forwarded to by `WindowsWindowInner::handle_size_change`. Requests a frame either way: it
/// retries a pending resize, or wakes the VSync worker to act on devices a failed resize
/// invalidated.
pub(crate) fn resize(window: &WindowsWindowInner, size: Size<DevicePixels>) {
    window.state.renderer.borrow_mut().resize(size);
    crate::fast::frame_schedule::FrameRequest::request(&window.state.fast_frame_request);
}

/// Forwarded to by `WindowsWindowInner::draw_window`: retries a resize that failed. Retrying
/// does not request another frame, which would spin on a size that cannot be allocated yet.
pub(crate) fn retry_resize(window: &WindowsWindowInner) {
    gpui_renderer_d3d11::fast::device_recovery::retry_resize(
        &mut window.state.renderer.borrow_mut(),
    );
}

/// Forwarded to by `WindowsWindowInner::handle_device_lost`: rebuilds the renderer on the
/// session's new devices, and returns whether it can draw again.
pub(crate) fn recover(window: &WindowsWindowInner, graphics: &GraphicsSession) -> bool {
    let recovered = gpui_renderer_d3d11::fast::device_recovery::recover(
        graphics,
        &mut window.state.renderer.borrow_mut(),
    );
    if !recovered {
        let failure = gpui_renderer_d3d11::fast::device_recovery::take_failure(
            &mut window.state.renderer.borrow_mut(),
        );
        if let Some(reason) = failure {
            tell(reason, &window.executor);
        }
        crate::fast::frame_schedule::FrameRequest::request(&window.state.fast_frame_request);
    }
    recovered
}
