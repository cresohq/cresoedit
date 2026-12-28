//! Scroll layers dropped a while after the last scroll.
//!
//! [`super::policy::keep`] and the renderers count frames to drop what is not
//! used, and an idle window draws none: after a scroll it kept the content
//! and the tiles of its layers until it had drawn 120 more frames. So the
//! first scroll that uses a layer starts one timer, which waits until nothing
//! has scrolled for [`DROP_AFTER_IDLE`], drops the layers and ends. The next
//! scroll starts another; between them nothing runs.
//!
//! The last frame may have been drawn from the layers: it holds their
//! content, and input still reaches it through them. Then the window is drawn
//! once more without layers, and they are dropped as that frame ends. After a
//! wheel, [`super::hover_freeze`] has drawn that frame already, and no other
//! is needed.
//!
//! What a container learned about itself ([`super::policy::LayerPolicy`]) is
//! small and stays, so scrolling again gets a layer as before.
//!
//! The renderers free the textures of the dropped tiles in
//! `PlatformWindow::release_scroll_layers`. Only the wgpu renderer has it: the Metal and the
//! Direct3D renderer keep the textures (at most 64 MiB per window) until the window has drawn
//! `LAYER_KEEP_FRAMES` more frames. Both have `TileCache::clear`; what is missing is a method of
//! the renderer that calls it, and one of the platform's window that calls that.

use std::time::Duration;

use gpui_scheduler::Instant;

use crate::{App, Window};

/// How long after the last scroll a window drops its layers. Longer than the
/// pauses of somebody reading while they scroll.
const DROP_AFTER_IDLE: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(crate) struct IdleDrop {
    /// When a container with a layer last scrolled.
    last_scroll: Option<Instant>,
    /// Whether the timer runs.
    waiting: bool,
    /// Whether the last frame may be drawn from layers.
    in_frame: bool,
    /// Whether the layers are to be dropped with the next frame drawn without them.
    requested: bool,
}

/// Notes that the frame being drawn paints or composites a layer, and whether
/// its container scrolled.
pub(crate) fn note_layer(window: &mut Window, cx: &App, scrolled: bool) {
    let idle = &mut window.fast_layers.idle_drop;
    idle.in_frame = true;
    if !scrolled {
        return;
    }
    idle.last_scroll = Some(cx.background_executor().now());
    if std::mem::replace(&mut idle.waiting, true) {
        return;
    }
    window
        .spawn(cx, async move |cx| {
            let mut wait = DROP_AFTER_IDLE;
            loop {
                cx.background_executor().timer(wait).await;
                match cx.update(|window, cx| drop_if_idle(window, cx)) {
                    Ok(Some(left)) => wait = left,
                    // Dropped, or the window is closed.
                    Ok(None) | Err(_) => break,
                }
            }
        })
        .detach();
}

/// Drops the layers if nothing scrolled for long enough, or returns how long
/// that still takes.
fn drop_if_idle(window: &mut Window, cx: &App) -> Option<Duration> {
    let idle = &mut window.fast_layers.idle_drop;
    let rested = idle.last_scroll.map_or(DROP_AFTER_IDLE, |at| {
        cx.background_executor().now().saturating_duration_since(at)
    });
    let left = DROP_AFTER_IDLE.saturating_sub(rested);
    if !left.is_zero() {
        return Some(left);
    }
    idle.waiting = false;
    window.drop_scroll_layers();
    None
}

/// Ends the frame being drawn: one drawn without layers drops them if asked to.
pub(crate) fn finish_frame(window: &mut Window) {
    if !window.refreshing {
        return;
    }
    // No layer is active in such a frame, and no view is drawn again from the last one.
    window.fast_layers.idle_drop.in_frame = false;
    if window.fast_layers.idle_drop.requested {
        drop_now(window);
    }
}

fn drop_now(window: &mut Window) {
    window.fast_layers.idle_drop.requested = false;
    for layer in window.fast_layers.layers.values_mut() {
        layer.invalidate_content();
        layer.input = Default::default();
    }
    window.platform_window.release_scroll_layers();
}

impl Window {
    /// Gives back the memory of this window's scroll layers
    /// and their tiles: at once, or with the next frame when the last one was
    /// drawn from them. For content that is gone for good; layers not
    /// scrolled for a few seconds are dropped by themselves.
    pub fn drop_scroll_layers(&mut self) {
        if self.fast_layers.idle_drop.in_frame {
            self.fast_layers.idle_drop.requested = true;
            self.refresh();
        } else {
            drop_now(self);
        }
    }

    /// How many scroll layers hold content, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn held_scroll_layers(&self) -> usize {
        let layers = self.fast_layers.layers.values();
        layers.filter(|layer| layer.record.is_some()).count()
    }

    /// How many frames this window has drawn, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drawn_frames(&self) -> u64 {
        self.fast_layers.frame
    }
}
