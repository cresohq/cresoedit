//! Scrolling, zooming and pointer input of a canvas tab. The host scrolls and zooms itself;
//! presses, drags and releases go to the extension in page coordinates.

use creso_extensions::editors::{CanvasPoint, Input, Modifiers, PointerAction};
use gpui_kit::{
    Context, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, ScrollEvent,
    Window, px,
};

use super::super::view::CustomEditorView;
use super::layout::{self, clamp_zoom};
use super::{CanvasState, Fit};

/// Pixels per line of a line-based scroll wheel.
const LINE: f32 = 40.0;

const fn modifiers_of(modifiers: gpui_kit::Modifiers) -> Modifiers {
    Modifiers {
        shift: modifiers.shift,
        control: modifiers.control,
        alt: modifiers.alt,
        platform: modifiers.platform,
    }
}

impl CanvasState {
    /// `position` (a window point) in viewport coordinates.
    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        (
            f32::from(position.x) - self.viewport[0],
            f32::from(position.y) - self.viewport[1],
        )
    }

    /// The page point under `position`; during a press, on the page it started on.
    pub(crate) fn point_at(&self, position: Point<Pixels>) -> Option<CanvasPoint> {
        let (x, y) = self.local(position);
        self.layout()
            .point_at(x + self.scroll.0, y + self.scroll.1, self.pressed)
    }

    /// Scrolls to `scroll` (clamped). Returns whether it moved.
    pub(crate) fn scroll_to(&mut self, scroll: (f32, f32)) -> bool {
        let before = self.scroll;
        if (scroll.1 - before.1).abs() > f32::EPSILON {
            self.ahead_down = scroll.1 > before.1;
        }
        self.scroll = scroll;
        self.clamp_scroll();
        self.scroll != before
    }

    /// Sets the zoom, keeping the point under `anchor` (viewport coordinates, the middle when
    /// `None`) in place. Returns whether it changed.
    pub(crate) fn zoom_to(&mut self, zoom: f32, anchor: Option<(f32, f32)>) -> bool {
        let zoom = clamp_zoom(zoom);
        self.fit = None;
        if (zoom - self.zoom).abs() < f32::EPSILON {
            return false;
        }
        let (width, height) = self.viewport_size();
        let anchor = anchor.unwrap_or((width / 2.0, height / 2.0));
        let held = self
            .layout()
            .point_at(anchor.0 + self.scroll.0, anchor.1 + self.scroll.1, None);
        self.zoom = zoom;
        // The page point under the anchor stays there (the gaps do not scale with the zoom).
        if let Some((x, y)) =
            held.and_then(|point| self.layout().to_content(point.page, point.x, point.y))
        {
            self.scroll = (x - anchor.0, y - anchor.1);
        }
        self.clamp_scroll();
        true
    }

    /// Fits the pages to the viewport and keeps following it.
    pub(crate) fn set_fit(&mut self, fit: Fit) -> bool {
        let before = (self.zoom, self.scroll);
        let anchor_y = self.scroll.1 / self.layout().size().1.max(1.0);
        self.fit = Some(fit);
        self.refit();
        // Keep roughly the same part of the document in view.
        self.scroll.1 = anchor_y * self.layout().size().1;
        self.clamp_scroll();
        before != (self.zoom, self.scroll)
    }
}

/// Redraws when an input changed the view.
fn notify_if(changed: bool, cx: &mut Context<'_, CustomEditorView>) {
    if changed {
        cx.notify();
    }
}

impl CustomEditorView {
    pub(super) fn on_canvas_scroll(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        cx.stop_propagation();
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let delta = event.delta.pixel_delta(px(LINE));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let changed = if event.modifiers.secondary(cx) {
            let factor = (1.0 + dy / 300.0).clamp(0.5, 2.0);
            let anchor = state.local(event.position);
            state.zoom_to(state.zoom * factor, Some(anchor))
        } else {
            state.scroll_to((state.scroll.0 - dx, state.scroll.1 - dy))
        };
        notify_if(changed, cx);
    }

    pub(super) fn on_canvas_pinch(
        &mut self,
        event: &PinchEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        cx.stop_propagation();
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let anchor = state.local(event.position);
        let changed = state.zoom_to(state.zoom * (1.0 + event.delta), Some(anchor));
        notify_if(changed, cx);
    }

    /// ⌘+ and ⌘−: the next zoom step around the middle of the view.
    pub(super) fn canvas_zoom_step(&mut self, zoom_in: bool, cx: &mut Context<'_, Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let changed = state.zoom_to(layout::next_zoom(state.zoom, zoom_in), None);
        notify_if(changed, cx);
    }

    pub(super) fn canvas_fit(&mut self, fit: Fit, cx: &mut Context<'_, Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let changed = state.set_fit(fit);
        notify_if(changed, cx);
    }

    /// 100 %.
    pub(super) fn canvas_actual_size(&mut self, cx: &mut Context<'_, Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let changed = state.zoom_to(1.0, None);
        notify_if(changed, cx);
    }

    fn send_pointer(
        &mut self,
        action: PointerAction,
        point: CanvasPoint,
        count: u8,
        modifiers: Modifiers,
        cx: &mut Context<'_, Self>,
    ) {
        self.send(
            Input::Pointer {
                action,
                point,
                count,
                modifiers,
            },
            cx,
        );
    }

    pub(super) fn on_canvas_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus.focus(window, cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(point) = state.point_at(event.position) else {
            return;
        };
        state.pressed = Some(point.page);
        let count = u8::try_from(event.click_count.clamp(1, 2)).unwrap_or(1);
        let modifiers = modifiers_of(event.modifiers);
        self.send_pointer(PointerAction::Down, point, count, modifiers, cx);
    }

    pub(super) fn on_canvas_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.canvas.as_ref() else {
            return;
        };
        if state.pressed.is_none() || event.pressed_button != Some(gpui_kit::MouseButton::Left) {
            return;
        }
        let Some(point) = state.point_at(event.position) else {
            return;
        };
        let modifiers = modifiers_of(event.modifiers);
        self.send_pointer(PointerAction::Drag, point, 0, modifiers, cx);
    }

    pub(super) fn on_canvas_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.pressed.is_none() {
            return;
        }
        let point = state.point_at(event.position);
        state.pressed = None;
        if let Some(point) = point {
            let modifiers = modifiers_of(event.modifiers);
            self.send_pointer(PointerAction::Up, point, 0, modifiers, cx);
        }
    }
}
