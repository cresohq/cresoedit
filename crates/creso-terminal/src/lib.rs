//! Pure Rust native PTY + VT100 terminal engine for CresoEdit.
//!
//! Zero UI dependencies: PTY output is decoded off the caller thread into lightweight,
//! span-coalesced [`TerminalSnapshot`] values ready for GPU rendering.

pub mod cells;
pub mod command;
pub mod emulator;
pub mod error;
pub mod mouse;
pub mod paste;
mod reflow;
mod remote;
pub mod search;
pub mod session;
pub mod snapshot;

pub use cells::{CellLayout, RowCell};
pub use command::{CommandSpec, TerminalExit, shell_command_args};
pub use emulator::TerminalEmulator;
pub use error::TerminalError;
pub use mouse::{
    MouseEncoding, MouseMode, MouseModifiers, TerminalInputModes, TerminalMouseButton,
    TerminalMouseEvent, TerminalMouseEventKind, encode_mouse, encode_wheel_arrows,
};
pub use paste::encode_paste;
pub use search::{
    TerminalMatch, TerminalText, TextPos, TextRow, find_matches, scroll_offset_to_reveal,
};
pub use session::TerminalSession;
pub use snapshot::{
    TerminalCellPos, TerminalColor, TerminalRow, TerminalSelectionRange, TerminalSnapshot,
    TerminalSpan, TerminalTextStyle,
};
