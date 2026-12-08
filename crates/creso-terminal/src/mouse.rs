//! Turns mouse input into the bytes a terminal sends to a program that asked for the mouse.
//!
//! Programs turn on mouse reporting with xterm's private modes (`CSI ?9h`, `?1000h`, `?1002h`,
//! `?1003h`) and pick an encoding (`?1005h` UTF-8, `?1006h` SGR). [`TerminalInputModes`] carries
//! what the program asked for; [`encode_mouse`] and [`encode_wheel_arrows`] build the bytes.

use crate::snapshot::TerminalCellPos;

/// Which mouse events the program asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseMode {
    /// No mouse reporting: the terminal keeps the mouse for selection and scrolling.
    #[default]
    Off,
    /// X10 (`?9`): button presses only, without modifiers.
    Press,
    /// Normal (`?1000`): presses and releases.
    PressRelease,
    /// Button-event (`?1002`): presses, releases, and moves while a button is held.
    ButtonMotion,
    /// Any-event (`?1003`): presses, releases, and every move between cells.
    AnyMotion,
}

/// How mouse reports are encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseEncoding {
    /// `CSI M` followed by three bytes (coordinates up to 223).
    #[default]
    Default,
    /// `CSI M` with UTF-8 encoded values (`?1005`, coordinates up to 2015).
    Utf8,
    /// `CSI < b ; x ; y M/m` (`?1006`), any coordinate.
    Sgr,
}

/// Input modes the running program set that change how mouse input is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TerminalInputModes {
    /// Which mouse events the program wants.
    pub mouse_mode: MouseMode,
    /// How the program wants mouse events encoded.
    pub mouse_encoding: MouseEncoding,
    /// Whether the program switched to the alternate screen (full-screen programs).
    pub alternate_screen: bool,
    /// Whether cursor keys send application sequences (`ESC O A` instead of `ESC [ A`).
    pub application_cursor: bool,
}

impl TerminalInputModes {
    /// Returns `true` while the program receives mouse buttons and the wheel.
    #[must_use]
    pub const fn reports_mouse(self) -> bool {
        !matches!(self.mouse_mode, MouseMode::Off)
    }

    /// Returns `true` when a mouse move should be sent; `button_held` is whether a button press
    /// was sent to the program and not released yet.
    #[must_use]
    pub const fn reports_motion(self, button_held: bool) -> bool {
        match self.mouse_mode {
            MouseMode::AnyMotion => true,
            MouseMode::ButtonMotion => button_held,
            MouseMode::Off | MouseMode::Press | MouseMode::PressRelease => false,
        }
    }

    /// Returns `true` when the wheel should send arrow keys instead of scrolling the scrollback:
    /// a full-screen program without mouse reporting (such as `less` or `man`).
    #[must_use]
    pub const fn wheel_sends_arrows(self) -> bool {
        self.alternate_screen && !self.reports_mouse()
    }
}

/// A mouse button or wheel direction as the program sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalMouseButton {
    /// Primary button.
    Left,
    /// Middle button (wheel click).
    Middle,
    /// Secondary button.
    Right,
    /// One wheel step up (away from the user).
    WheelUp,
    /// One wheel step down (toward the user).
    WheelDown,
}

impl TerminalMouseButton {
    /// xterm's button number before modifiers and the motion flag are added.
    const fn code(self) -> u32 {
        match self {
            Self::Left => 0,
            Self::Middle => 1,
            Self::Right => 2,
            Self::WheelUp => 64,
            Self::WheelDown => 65,
        }
    }

    const fn is_wheel(self) -> bool {
        matches!(self, Self::WheelUp | Self::WheelDown)
    }
}

/// What happened with the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalMouseEventKind {
    /// A button was pressed (a wheel step is a press without a release).
    Press(TerminalMouseButton),
    /// A button was released.
    Release(TerminalMouseButton),
    /// The mouse moved to another cell, with the button held (if any).
    Motion(Option<TerminalMouseButton>),
}

/// Modifier keys held during a mouse event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MouseModifiers {
    /// `Shift`.
    pub shift: bool,
    /// `Alt` / `Option` (reported as Meta).
    pub alt: bool,
    /// `Control`.
    pub control: bool,
}

impl MouseModifiers {
    const fn bits(self) -> u32 {
        let mut bits = 0;
        if self.shift {
            bits |= 4;
        }
        if self.alt {
            bits |= 8;
        }
        if self.control {
            bits |= 16;
        }
        bits
    }
}

/// One mouse event at a viewport cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalMouseEvent {
    /// Press, release, or move.
    pub kind: TerminalMouseEventKind,
    /// Zero-based viewport cell under the pointer.
    pub cell: TerminalCellPos,
    /// Modifier keys held.
    pub modifiers: MouseModifiers,
}

/// Flag added to the button number for mouse moves.
const MOTION_FLAG: u32 = 32;
/// Button number for "no button" (releases in the legacy encodings, hover moves).
const NO_BUTTON: u32 = 3;
/// Offset added to every value in the legacy (`CSI M`) encodings.
const LEGACY_OFFSET: u32 = 32;
/// Largest value the UTF-8 encoding can carry (two-byte UTF-8).
const UTF8_MAX_VALUE: u32 = 0x7ff;

/// Encodes `event` for a program with `modes`, or returns `None` when the program does not want
/// this event (wrong mode, wheel release) or the cell cannot be expressed in its encoding.
#[must_use]
pub fn encode_mouse(event: TerminalMouseEvent, modes: TerminalInputModes) -> Option<Vec<u8>> {
    let mode = modes.mouse_mode;
    let wanted = match event.kind {
        TerminalMouseEventKind::Press(_) => !matches!(mode, MouseMode::Off),
        TerminalMouseEventKind::Release(button) => {
            !button.is_wheel() && !matches!(mode, MouseMode::Off | MouseMode::Press)
        }
        TerminalMouseEventKind::Motion(button) => modes.reports_motion(button.is_some()),
    };
    if !wanted {
        return None;
    }
    let sgr = matches!(modes.mouse_encoding, MouseEncoding::Sgr);
    let base = match event.kind {
        TerminalMouseEventKind::Press(button) => button.code(),
        TerminalMouseEventKind::Release(button) if sgr => button.code(),
        TerminalMouseEventKind::Release(_) => NO_BUTTON,
        TerminalMouseEventKind::Motion(button) => {
            button.map_or(NO_BUTTON, TerminalMouseButton::code) | MOTION_FLAG
        }
    };
    // X10 mode reports no modifiers.
    let modifiers = if matches!(mode, MouseMode::Press) {
        0
    } else {
        event.modifiers.bits()
    };
    let code = base | modifiers;
    let x = u32::from(event.cell.col) + 1;
    let y = u32::from(event.cell.row) + 1;
    match modes.mouse_encoding {
        MouseEncoding::Sgr => {
            let end = if matches!(event.kind, TerminalMouseEventKind::Release(_)) {
                'm'
            } else {
                'M'
            };
            Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes())
        }
        MouseEncoding::Default => {
            let mut out = b"\x1b[M".to_vec();
            for value in [code, x, y] {
                out.push(u8::try_from(value + LEGACY_OFFSET).ok()?);
            }
            Some(out)
        }
        MouseEncoding::Utf8 => {
            let mut out = b"\x1b[M".to_vec();
            let mut utf8 = [0_u8; 4];
            for value in [code, x, y] {
                let ch = Some(value + LEGACY_OFFSET)
                    .filter(|&v| v <= UTF8_MAX_VALUE)
                    .and_then(char::from_u32)?;
                out.extend_from_slice(ch.encode_utf8(&mut utf8).as_bytes());
            }
            Some(out)
        }
    }
}

/// Arrow keys for `lines` wheel steps (positive = up), for full-screen programs without mouse
/// reporting. Empty for `0`.
#[must_use]
pub fn encode_wheel_arrows(lines: isize, application_cursor: bool) -> Vec<u8> {
    let key = match (lines > 0, application_cursor) {
        (true, false) => b"\x1b[A",
        (true, true) => b"\x1bOA",
        (false, false) => b"\x1b[B",
        (false, true) => b"\x1bOB",
    };
    key.repeat(lines.unsigned_abs())
}

#[cfg(test)]
mod tests;
