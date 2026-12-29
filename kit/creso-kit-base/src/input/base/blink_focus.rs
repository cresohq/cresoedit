//! Ends the blinking of an input that lost the focus without a blur.
//!
//! The window reports focus and blur by comparing two frames. An input that had the focus only
//! in between, when its window was activated at that moment, was told to blink and never to stop.
//! It drew no cursor, but redrew itself twice a second for as long as it was open.

use gpui::{Context, Entity, Window};

use super::{blink_cursor::BlinkCursor, kind::InputModeKind, state::InputBaseState};

impl<M: InputModeKind> InputBaseState<M> {
    /// The cursor was shown or hidden.
    pub(super) fn on_blink(
        &mut self,
        cursor: Entity<BlinkCursor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shows_cursor =
            self.focus_handle.is_focused(window) || M::is_context_menu_open(self, cx);
        // A focus that has just moved here is known before the cursor starts.
        if !shows_cursor && cursor.read(cx).visible() {
            cursor.update(cx, |cursor, cx| cursor.stop(cx));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc, time::Duration};

    use gpui::{
        AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render,
        TestAppContext, Window, div,
    };

    use crate::input::InputState;

    struct TwoInputs([Entity<InputState>; 2]);

    impl Render for TwoInputs {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().children(self.0.clone())
        }
    }

    #[gpui::test]
    fn an_input_focused_only_between_two_frames_stops_blinking(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            TwoInputs([(); 2].map(|()| cx.new(|cx| InputState::new(window, cx))))
        });
        let [passed, focused] = view.read_with(cx, |view, _| view.0.clone());
        cx.run_until_parked();
        // The window is activated while the first input has the focus, which moves on before a frame.
        cx.update(|window, cx| {
            for input in [&passed, &focused] {
                input.focus_handle(cx).focus(window, cx);
                input.update(cx, |input, cx| {
                    input.blink_cursor.update(cx, |cursor, cx| cursor.start(cx));
                });
                if input == &passed {
                    // What the start tells the input arrives after the focus moved on.
                    focused.focus_handle(cx).focus(window, cx);
                }
            }
        });
        cx.run_until_parked();

        let count = |input: &Entity<InputState>, cx: &mut gpui::VisualTestContext| {
            let count = Rc::new(Cell::new(0));
            let counted = count.clone();
            cx.update(|_, cx| {
                cx.observe(input, move |_, _| counted.set(counted.get() + 1))
                    .detach();
            });
            count
        };
        let (redrawn, blinks) = (count(&passed, cx), count(&focused, cx));
        for _ in 0..6 {
            cx.executor().advance_clock(Duration::from_millis(500));
            cx.run_until_parked();
        }
        assert_eq!(redrawn.get(), 0, "the input without focus is redrawn");
        assert!(blinks.get() >= 5, "the focused input blinks");
    }
}
