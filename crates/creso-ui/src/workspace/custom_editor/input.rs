//! Keyboard, mouse and scroll handling of a custom editor tab.

use creso_extensions::editors::{Input, Modifiers};
use gpui_kit::{
    Context, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent,
    Window, px,
};

use super::geometry::{self, ROW_HEIGHT, SCROLLBAR_WIDTH};
use super::keys::{KeyAction, Press, action};
use super::model::{Move, navigate};
use super::view::CustomEditorView;

/// A mouse drag in the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drag {
    /// Extending the selection.
    Select,
    /// Moving the scrollbar.
    Scrollbar,
}

const fn modifiers_of(modifiers: gpui_kit::Modifiers) -> Modifiers {
    Modifiers {
        shift: modifiers.shift,
        control: modifiers.control,
        alt: modifiers.alt,
        platform: modifiers.platform,
    }
}

/// Command on macOS, Control elsewhere.
const fn secondary(modifiers: gpui_kit::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

impl CustomEditorView {
    pub(super) fn visible_rows(&self) -> u64 {
        geometry::visible_rows(self.viewport[3])
    }

    pub(super) fn set_viewport(&mut self, viewport: [f32; 4], cx: &mut Context<'_, Self>) {
        if geometry::same_viewport(self.viewport, viewport) {
            return;
        }
        self.viewport = viewport;
        self.clamp_top();
        cx.notify();
    }

    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let keystroke = &event.keystroke;
        let press = Press {
            key: &keystroke.key,
            key_char: keystroke.key_char.as_deref(),
            modifiers: modifiers_of(keystroke.modifiers),
            secondary: secondary(keystroke.modifiers),
        };
        if self.canvas_scroll_key(&press, cx) {
            cx.stop_propagation();
            return;
        }
        let Some(action) = action(press, self.layout.own_navigation, self.layout.read_only) else {
            return;
        };
        cx.stop_propagation();
        match action {
            KeyAction::Move { movement, extend } => self.move_cursor(movement, extend, cx),
            KeyAction::Send(Input::Text { ref text }) if self.edit_cell(Some(text), window, cx) => {
            }
            KeyAction::Send(Input::Key { ref key, .. })
                if matches!(key.as_str(), "f2" | "enter") && self.edit_cell(None, window, cx) => {}
            KeyAction::Send(input) => self.send(input, cx),
        }
    }

    fn move_cursor(&mut self, movement: Move, extend: bool, cx: &mut Context<'_, Self>) {
        let columns = u16::try_from(self.layout.columns.len()).unwrap_or(u16::MAX);
        let next = navigate(
            self.selection,
            movement,
            extend,
            self.layout.rows,
            columns,
            self.visible_rows().saturating_sub(1),
        );
        if next != self.selection {
            self.selection = next;
            self.reveal_cursor();
            self.selection_moved(cx);
        }
    }

    /// The host moved the cursor: redraw, and tell the extension when it asked for it.
    pub(super) fn selection_moved(&mut self, cx: &mut Context<'_, Self>) {
        if self.layout.selection_events && !self.layout.own_navigation {
            self.send_selection(cx);
        }
        cx.notify();
    }

    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let delta = f32::from(event.delta.pixel_delta(px(ROW_HEIGHT)).y);
        let max = self.layout.rows.saturating_sub(self.visible_rows());
        let next = geometry::scrolled(self.top, -delta, &mut self.scroll_remainder, max);
        if next != self.top {
            self.top = next;
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// The point relative to the rows' top-left corner.
    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        (
            f32::from(position.x) - self.viewport[0],
            f32::from(position.y) - self.viewport[1],
        )
    }

    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus.focus(window, cx);
        let (x, y) = self.local(event.position);
        if x >= self.viewport[2] - SCROLLBAR_WIDTH && self.layout.rows > self.visible_rows() {
            self.drag = Some(Drag::Scrollbar);
            self.scroll_to_track(y, cx);
            return;
        }
        let Some(cell) = self.cell_at(x, y) else {
            return;
        };
        self.drag = Some(Drag::Select);
        self.last_drag = Some(cell);
        let modifiers = modifiers_of(event.modifiers);
        if !self.layout.own_navigation {
            let anchor = modifiers
                .shift
                .then(|| self.selection.anchor.unwrap_or(self.selection.cursor));
            self.selection.cursor = cell;
            self.selection.anchor = anchor;
            cx.notify();
        }
        let count = u8::try_from(event.click_count.min(2)).unwrap_or(1);
        if count == 2 && !self.layout.own_navigation && self.edit_cell(None, window, cx) {
            return;
        }
        self.send(
            Input::Click {
                cell,
                count,
                modifiers,
            },
            cx,
        );
    }

    pub(super) fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (x, y) = self.local(event.position);
        match self.drag {
            Some(Drag::Scrollbar) => self.scroll_to_track(y, cx),
            Some(Drag::Select) => {
                let y = y.clamp(0.0, (self.viewport[3] - 1.0).max(0.0));
                let Some(cell) = self.cell_at(x.max(0.0), y) else {
                    return;
                };
                if self.layout.own_navigation {
                    self.send_drag(cell, cx);
                } else if cell != self.selection.cursor {
                    self.selection.anchor =
                        Some(self.selection.anchor.unwrap_or(self.selection.cursor));
                    self.selection.cursor = cell;
                    self.reveal_cursor();
                    self.selection_moved(cx);
                }
            }
            _ => {}
        }
    }

    fn cell_at(&self, x: f32, y: f32) -> Option<creso_extensions::editors::Cell> {
        let (_, char_width) = self.char_width.clone()?;
        let mut cell = geometry::cell_at(
            x,
            y,
            char_width,
            self.layout.row_header_width,
            self.layout.columns.get(self.columns.clone())?,
            self.top,
            self.layout.rows,
        )?;
        cell.column = cell
            .column
            .checked_add(u16::try_from(self.columns.start).ok()?)?;
        Some(cell)
    }

    fn scroll_to_track(&mut self, y: f32, cx: &mut Context<'_, Self>) {
        let next =
            geometry::top_for_track(y, self.viewport[3], self.layout.rows, self.visible_rows());
        if next != self.top {
            self.top = next;
            cx.notify();
        }
    }
}
