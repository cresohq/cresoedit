//! Closing one of the open dialogs.

use gpui::{Context, Window};

use super::WindowState;

impl WindowState {
    /// Identifies the newest dialog that is not already closing.
    pub(crate) fn newest_dialog_id(&self) -> Option<usize> {
        let mut newest_first = self.active_dialogs.iter().rev();
        newest_first
            .find(|dialog| !dialog.closing)
            .map(|dialog| dialog.id)
    }

    /// Closes the dialog `id` wherever it is in the stack, if it is still open.
    ///
    /// Focus stays where it is while another dialog is above; that one then
    /// gives it back to where the closed dialog was opened from.
    pub(crate) fn close_dialog_by_id(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<'_, WindowState>,
    ) {
        if self.newest_dialog_id() == Some(id) {
            self.close_dialog(window, cx);
            return;
        }
        let Some(ix) = self
            .active_dialogs
            .iter()
            .position(|dialog| dialog.id == id && !dialog.closing)
        else {
            return;
        };
        let previous = self.close_dialog_at(ix, window, cx);
        // Without an exit transition the dialog above took its place.
        let above = self
            .active_dialogs
            .iter_mut()
            .skip(ix)
            .find(|dialog| dialog.id != id && !dialog.closing);
        if let Some(above) = above {
            above.previous_focused_handle = previous.map(|handle| handle.downgrade());
        }
        cx.notify();
    }

    pub fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<'_, WindowState>) {
        if let Some(handle) = self.close_dialog_internal(window, cx) {
            window.focus(&handle, cx);
        }
        gpui_base::TextSelection::clear(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, Focusable as _, TestAppContext};

    use super::WindowState;
    use crate::WindowExt as _;
    use crate::input::InputState;

    /// A dialog below another one closes alone, and the focus finds its way back past it.
    #[gpui::test]
    fn a_dialog_below_another_one_closes_alone(cx: &mut TestAppContext) {
        cx.update(crate::init);
        for reduce_motion in [true, false] {
            let (_, cx) = cx.add_window_view(|window, cx| {
                let view = cx.new(|_| gpui::Empty);
                crate::Root::new(view, window, cx)
            });
            cx.update(|_, cx| cx.set_reduce_motion(reduce_motion));
            let background = cx.update(|window, cx| cx.new(|cx| InputState::new(window, cx)));
            cx.update(|window, cx| background.focus_handle(cx).focus(window, cx));
            let ids = ["First", "Second"].map(|title| {
                cx.update(|window, cx| {
                    window.open_dialog(cx, move |dialog, _, _| dialog.title(title));
                    window.active_dialog_id(cx)
                })
            });
            cx.run_until_parked();
            let [Some(first), Some(second)] = ids else {
                panic!("both are open: {ids:?}");
            };
            let open = |cx: &mut gpui::VisualTestContext| {
                cx.update(|window, cx| {
                    let dialogs = &WindowState::read(window, cx).active_dialogs;
                    let open = dialogs.iter().filter(|dialog| !dialog.closing);
                    open.map(|dialog| dialog.id).collect::<Vec<_>>()
                })
            };
            for _ in 0..2 {
                // Closing it once more does nothing.
                cx.update(|window, cx| window.close_dialog_by_id(first, cx));
                assert_eq!(open(cx), [second]);
            }
            cx.update(|window, cx| {
                window.close_dialog_by_id(second, cx);
                assert!(background.focus_handle(cx).is_focused(window));
            });
            assert_eq!(open(cx), [] as [usize; 0]);
        }
    }
}
