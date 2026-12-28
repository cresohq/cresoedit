use gpui::{
    App, ClickEvent, InteractiveElement, OngoingScroll, Pixels, Point, ScrollDelta, Size, Stateful,
    StatefulInteractiveElement, TouchPhase, Window,
};

pub(crate) fn wheel_pixels(
    delta: ScrollDelta,
    line_height: Pixels,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    delta.pixel_delta_for_viewport(line_height, viewport)
}

/// Locks a scroll gesture to one axis.
pub trait OngoingScrollExt {
    /// Locks a wheel delta to the axis its gesture started on.
    fn lock_axis(&mut self, delta: &mut Point<Pixels>, touch_phase: TouchPhase);
}

impl OngoingScrollExt for OngoingScroll {
    fn lock_axis(&mut self, delta: &mut Point<Pixels>, touch_phase: TouchPhase) {
        self.filter(delta, touch_phase);
    }
}

pub trait InteractiveElementExt: InteractiveElement {
    /// Locks scrolling to the gesture's dominant axis.
    fn lock_scroll_axis(self) -> Self
    where
        Self: Sized + StatefulInteractiveElement,
    {
        self.restrict_scroll_to_axis()
    }

    /// Set the listener for a double click event.
    fn on_double_click(
        mut self,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self
    where
        Self: Sized,
    {
        self.interactivity().on_click(move |event, window, cx| {
            if event.click_count() == 2 {
                listener(event, window, cx);
            }
        });
        self
    }
}

impl<E: InteractiveElement> InteractiveElementExt for Stateful<E> {}
