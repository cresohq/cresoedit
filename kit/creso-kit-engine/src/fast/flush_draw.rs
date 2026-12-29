//! Draws the dirty windows of a test app at the end of an update, where a
//! program waits for the platform to ask for a frame.

use crate::{App, AppContext as _};

impl App {
    /// Draws every dirty window of a test app. Returns whether the frames
    /// dropped entities or focus handles, such as the state of an element
    /// they no longer have: those still have to be released, as a program
    /// does at the end of the update that drew its frame.
    pub(crate) fn draw_dirty_test_windows(&mut self) -> bool {
        if !matches!(self.mode, crate::GpuiMode::Test { .. }) {
            return false;
        }
        let dirty = self
            .windows
            .values()
            .filter_map(|window| {
                let window = window.as_deref()?;
                window.invalidator.is_dirty().then_some(window.handle)
            })
            .collect::<Vec<_>>();
        for window in dirty {
            self.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
        }
        let dropped_entities = !self
            .entities
            .ref_counts
            .read()
            .dropped_entity_ids
            .is_empty();
        dropped_entities || !self.focus_handles.read().dropped_handles.is_empty()
    }
}
