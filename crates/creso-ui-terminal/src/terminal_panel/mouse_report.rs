//! Sends clicks, drags, and the wheel to programs that turned on mouse reporting, and turns the
//! wheel into arrow keys for full-screen programs without it (`less`, `man`, `git log`).
//!
//! `Shift` (and `Cmd` on macOS) keeps the mouse with the terminal for selection and links.

use creso_kit::{
    Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent,
};
use creso_terminal::{
    MouseModifiers, TerminalCellPos, TerminalInputModes, TerminalMouseButton, TerminalMouseEvent,
    TerminalMouseEventKind, encode_mouse, encode_wheel_arrows,
};
use num_traits::ToPrimitive as _;
use tracing::warn;

use super::TerminalView;
use super::grid::SCROLL_PIXELS_PER_LINE;

/// Most wheel steps sent for one scroll event.
const MAX_WHEEL_STEPS: f32 = 64.0;

/// Maps a platform button to the program's button (`None` for back/forward buttons).
pub(super) const fn terminal_button(button: MouseButton) -> Option<TerminalMouseButton> {
    match button {
        MouseButton::Left => Some(TerminalMouseButton::Left),
        MouseButton::Middle => Some(TerminalMouseButton::Middle),
        MouseButton::Right => Some(TerminalMouseButton::Right),
        MouseButton::Navigate(_) => None,
    }
}

/// Modifiers the program can see (`Cmd`/`Super` cannot be reported).
pub(super) const fn mouse_modifiers(modifiers: Modifiers) -> MouseModifiers {
    MouseModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
    }
}

/// `Shift` (like other terminals) and `Cmd`/`Super` keep the mouse with the terminal itself.
pub(super) const fn keeps_mouse_local(modifiers: Modifiers) -> bool {
    modifiers.shift || modifiers.platform
}

/// Where a mouse press in the terminal canvas goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PressRoute {
    /// To the program, which turned on mouse reporting.
    Program,
    /// Opens the terminal's right-click menu.
    ContextMenu,
    /// Stays with the terminal (selection and links for the left button, else nothing).
    Terminal,
}

/// Routes a press of `button`: a program that reports the mouse gets it unless `Shift` (or
/// `Cmd`/`Super`) keeps it local; a right-click that stays local opens the menu. While a selection
/// drag is in progress every press stays with the terminal.
pub(super) fn route_press(
    button: MouseButton,
    modifiers: Modifiers,
    selecting: bool,
    program_reports_mouse: bool,
) -> PressRoute {
    if selecting {
        return PressRoute::Terminal;
    }
    if program_reports_mouse && !keeps_mouse_local(modifiers) && terminal_button(button).is_some() {
        return PressRoute::Program;
    }
    if button == MouseButton::Right {
        PressRoute::ContextMenu
    } else {
        PressRoute::Terminal
    }
}

/// Wheel delta in lines (positive = up), with the same pixel scale as scrollback scrolling.
pub(super) fn wheel_lines(delta: &ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(pt) | ScrollDelta::Pages(pt) => pt.y,
        ScrollDelta::Pixels(pt) => f32::from(pt.y) / SCROLL_PIXELS_PER_LINE,
    }
}

/// Collects fractional wheel deltas (trackpads) into whole steps.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct WheelSteps {
    remainder: f32,
}

impl WheelSteps {
    /// Adds `lines` and returns the whole steps to send now (positive = up, at most 64 a call).
    pub(super) fn push(&mut self, lines: f32) -> isize {
        if !lines.is_finite() || lines == 0.0 {
            return 0;
        }
        // Turning the wheel around drops what was left of the other direction.
        if self.remainder != 0.0 && self.remainder.signum() != lines.signum() {
            self.remainder = 0.0;
        }
        let total = self.remainder + lines;
        let steps = total.trunc();
        self.remainder = total - steps;
        steps
            .clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS)
            .to_isize()
            .unwrap_or(0)
    }
}

/// Buttons whose press went to the program, so their release and drags go there too.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct MouseReport {
    pressed: [bool; 3],
    /// The button reported with drags (the latest press still held).
    drag_button: Option<TerminalMouseButton>,
    /// Cell of the last report, so moves inside one cell send nothing.
    last_cell: Option<TerminalCellPos>,
    wheel: WheelSteps,
}

const fn button_slot(button: TerminalMouseButton) -> Option<usize> {
    match button {
        TerminalMouseButton::Left => Some(0),
        TerminalMouseButton::Middle => Some(1),
        TerminalMouseButton::Right => Some(2),
        TerminalMouseButton::WheelUp | TerminalMouseButton::WheelDown => None,
    }
}

const SLOT_BUTTONS: [TerminalMouseButton; 3] = [
    TerminalMouseButton::Left,
    TerminalMouseButton::Middle,
    TerminalMouseButton::Right,
];

impl MouseReport {
    /// Notes a press sent to the program at `cell`.
    pub(super) fn press(&mut self, button: TerminalMouseButton, cell: TerminalCellPos) {
        if let Some(slot) = button_slot(button)
            && let Some(pressed) = self.pressed.get_mut(slot)
        {
            *pressed = true;
            self.drag_button = Some(button);
        }
        self.last_cell = Some(cell);
    }

    /// Notes a release; returns `true` when the press had gone to the program.
    pub(super) fn release(&mut self, button: TerminalMouseButton) -> bool {
        let Some(pressed) = button_slot(button).and_then(|slot| self.pressed.get_mut(slot)) else {
            return false;
        };
        let was_pressed = std::mem::replace(pressed, false);
        if self.drag_button == Some(button) {
            self.drag_button = SLOT_BUTTONS
                .iter()
                .zip(self.pressed)
                .find_map(|(button, pressed)| pressed.then_some(*button));
        }
        was_pressed
    }

    /// Forgets held buttons (their release happened where the terminal could not see it).
    pub(super) const fn release_all(&mut self) {
        self.pressed = [false; 3];
        self.drag_button = None;
    }

    /// The held button reported with drags.
    pub(super) const fn drag_button(&self) -> Option<TerminalMouseButton> {
        self.drag_button
    }

    /// Records the pointer at `cell`; returns `true` when it moved to another cell.
    pub(super) fn move_to(&mut self, cell: TerminalCellPos) -> bool {
        let moved = self.last_cell != Some(cell);
        self.last_cell = Some(cell);
        moved
    }
}

impl TerminalView {
    /// Input modes of the active tab when mouse input may go to its program.
    fn program_modes(&self) -> Option<TerminalInputModes> {
        let tab = self.active_tab().filter(|tab| !tab.is_read_only())?;
        let snapshot = &tab.frame.as_ref()?.snapshot;
        (snapshot.is_alive && snapshot.scrollback_offset == 0).then_some(snapshot.input_modes)
    }

    /// Where `event` goes (see [`route_press`]).
    pub(super) fn press_route(&self, event: &MouseDownEvent) -> PressRoute {
        let reports_mouse = self
            .program_modes()
            .is_some_and(TerminalInputModes::reports_mouse);
        route_press(event.button, event.modifiers, self.selecting, reports_mouse)
    }

    /// Cell under `position` in the active frame.
    fn pointer_cell(&self, position: Point<Pixels>) -> Option<TerminalCellPos> {
        let snapshot = &self.active_frame()?.snapshot;
        self.cell_at_pointer(position, snapshot)
    }

    fn write_to_program(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(session) = self.active_session()
            && let Err(err) = session.write_bytes(bytes)
        {
            warn!(?err, "Terminal mouse report write failed");
        }
    }

    fn send_mouse(
        &self,
        kind: TerminalMouseEventKind,
        cell: TerminalCellPos,
        modifiers: Modifiers,
        modes: TerminalInputModes,
    ) {
        let event = TerminalMouseEvent {
            kind,
            cell,
            modifiers: mouse_modifiers(modifiers),
        };
        if let Some(bytes) = encode_mouse(event, modes) {
            self.write_to_program(&bytes);
        }
    }

    /// Sends a press routed to the program (see [`Self::press_route`]); returns `true` when the
    /// program took it.
    pub(super) fn report_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(modes) = self.program_modes().filter(|modes| modes.reports_mouse()) else {
            return false;
        };
        let Some(button) = terminal_button(event.button) else {
            return false;
        };
        let Some(cell) = self.pointer_cell(event.position) else {
            return false;
        };
        self.send_mouse(
            TerminalMouseEventKind::Press(button),
            cell,
            event.modifiers,
            modes,
        );
        self.mouse_report.press(button, cell);
        if self.selection.take().is_some() {
            cx.notify();
        }
        true
    }

    /// Sends a move to the program when its mode asks for it; returns `true` when handled.
    ///
    /// Does no work unless the program is in any-event mode, or in button-event mode with a
    /// button held.
    pub(super) fn report_mouse_move(&mut self, event: &MouseMoveEvent) -> bool {
        if event.pressed_button.is_none() && self.mouse_report.drag_button().is_some() {
            self.mouse_report.release_all();
        }
        let held = self.mouse_report.drag_button();
        if self.selecting || (held.is_none() && keeps_mouse_local(event.modifiers)) {
            return false;
        }
        let Some(modes) = self
            .program_modes()
            .filter(|modes| modes.reports_motion(held.is_some()))
        else {
            return false;
        };
        let Some(cell) = self.pointer_cell(event.position) else {
            return false;
        };
        if self.mouse_report.move_to(cell) {
            self.send_mouse(
                TerminalMouseEventKind::Motion(held),
                cell,
                event.modifiers,
                modes,
            );
        }
        true
    }

    /// Sends the release of a press that went to the program; returns `true` when it did.
    pub(super) fn report_mouse_up(&mut self, event: &MouseUpEvent) -> bool {
        let Some(button) = terminal_button(event.button) else {
            return false;
        };
        if !self.mouse_report.release(button) {
            return false;
        }
        if let Some(modes) = self.program_modes()
            && let Some(cell) = self.pointer_cell(event.position)
        {
            self.send_mouse(
                TerminalMouseEventKind::Release(button),
                cell,
                event.modifiers,
                modes,
            );
        }
        true
    }

    /// Sends wheel steps to the program, or arrow keys to a full-screen program without mouse
    /// reporting; returns `true` when the scroll was handled here.
    pub(super) fn report_scroll(&mut self, event: &ScrollEvent) -> bool {
        if keeps_mouse_local(event.modifiers) {
            return false;
        }
        let Some(modes) = self
            .program_modes()
            .filter(|modes| modes.reports_mouse() || modes.wheel_sends_arrows())
        else {
            return false;
        };
        let steps = self.mouse_report.wheel.push(wheel_lines(&event.delta));
        if steps == 0 {
            return true;
        }
        if !modes.reports_mouse() {
            self.write_to_program(&encode_wheel_arrows(steps, modes.application_cursor));
            return true;
        }
        let Some(cell) = self.pointer_cell(event.position) else {
            return true;
        };
        let button = if steps > 0 {
            TerminalMouseButton::WheelUp
        } else {
            TerminalMouseButton::WheelDown
        };
        let wheel = TerminalMouseEvent {
            kind: TerminalMouseEventKind::Press(button),
            cell,
            modifiers: mouse_modifiers(event.modifiers),
        };
        if let Some(step) = encode_mouse(wheel, modes) {
            self.write_to_program(&step.repeat(steps.unsigned_abs()));
        }
        true
    }
}

#[cfg(test)]
mod tests;
