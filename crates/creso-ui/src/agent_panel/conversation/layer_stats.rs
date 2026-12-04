//! Opt-in scroll-layer diagnostics for render measurements.
//!
//! Built with `--features layer-stats`, the timeline logs gpui-fast's layer counters to the
//! `creso_render` target once a second while it renders (on every scroll frame): how many frames
//! composited a layer, painted one again, or demoted one. Without the feature, [`sample`] is empty.

use gpui_kit::Window;

/// Logs and resets the window's layer counters if a second has passed since the last sample.
#[cfg(feature = "layer-stats")]
pub(super) fn sample(window: &mut Window) {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    let now = Instant::now();
    let due = LAST.with(|last| {
        let due = last
            .get()
            .is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1));
        if due {
            last.set(Some(now));
        }
        due
    });
    if !due {
        return;
    }
    let stats = window.layout_stats();
    window.reset_layout_stats();
    tracing::info!(
        target: "creso_render",
        frames = stats.frames,
        composited = stats.layer_frames_composited,
        repainted = stats.layer_frames_repainted,
        demoted = stats.layers_demoted,
        input_rebuilds = stats.layer_rebuilds_for_input,
        tiles_dirtied = stats.tiles_dirtied,
        views_built = stats.views_built,
        views_reused = stats.views_reused,
        "scroll layers"
    );
}

/// Without `layer-stats`, sampling does nothing.
#[cfg(not(feature = "layer-stats"))]
pub(super) const fn sample(_window: &mut Window) {}
