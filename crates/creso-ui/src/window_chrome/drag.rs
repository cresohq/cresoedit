//! Empty space in the top rows that moves the window.

use creso_kit::base::TextSelection;
use creso_kit::component::GlobalState;
use creso_kit::{
    App, ClickEvent, Decorations, Div, ElementId, InteractiveElement as _, IntoElement,
    MouseButton, MouseMoveEvent, RenderOnce, StatefulInteractiveElement as _, Window,
    WindowControlArea, prelude::FluentBuilder as _,
};

/// Makes `area` move the window.
pub(super) fn drag_area(id: impl Into<ElementId>, area: Div) -> impl IntoElement {
    DragArea {
        id: id.into(),
        area,
    }
}

#[derive(IntoElement)]
struct DragArea {
    id: ElementId,
    area: Div,
}

impl RenderOnce for DragArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let area = self
            .area
            .id(self.id.clone())
            .window_control_area(WindowControlArea::Drag);
        if cfg!(target_os = "macos") {
            return area.on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move();
            });
        }
        // The move starts with the first motion, not with the press: a click or a double-click
        // must reach the app, and a tiling window manager would lift the window out of its tile.
        let pressed = window.use_keyed_state(self.id, cx, |_, _| false);
        let (press, release, outside) = (pressed.clone(), pressed.clone(), pressed.clone());
        area.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            let pressed = !window.default_prevented();
            press.update(cx, |state, _| *state = pressed);
            // On Windows the move loop swallows the release, so a text selection started by
            // this press would follow the pointer afterwards.
            GlobalState::suppress_text_selection(cx);
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            release.update(cx, |state, _| *state = false);
        })
        .on_mouse_down_out(move |_, _, cx| outside.update(cx, |state, _| *state = false))
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            let held = event.pressed_button == Some(MouseButton::Left);
            if pressed.update(cx, |state, _| std::mem::take(state)) && held {
                // The system swallows the release that would end these.
                TextSelection::end(window, cx);
                cx.stop_active_drag(window);
                window.start_window_move();
            }
        })
        // Windows handles both itself for a drag area.
        .when(cfg!(target_os = "linux"), |area| {
            area.on_click(|event: &ClickEvent, window, _| {
                if event.click_count() == 2 {
                    window.zoom_window();
                }
            })
            .on_mouse_down(MouseButton::Right, |event, window, _| {
                if matches!(window.window_decorations(), Decorations::Client { .. }) {
                    window.show_window_menu(event.position);
                }
            })
        })
    }
}
