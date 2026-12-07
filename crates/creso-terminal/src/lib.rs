//! Pure Rust native PTY + VT100 terminal engine for CresoEdit.
//!
//! Zero UI dependencies: PTY output is decoded off the caller thread into lightweight,
//! span-coalesced [`TerminalSnapshot`] values ready for GPU rendering.

pub mod command;
pub mod emulator;
pub mod error;
pub mod paste;
mod reflow;
pub mod session;
pub mod snapshot;

pub use command::{CommandSpec, TerminalExit, shell_command_args};
pub use emulator::TerminalEmulator;
pub use error::TerminalError;
pub use paste::encode_paste;
pub use session::TerminalSession;
pub use snapshot::{
    TerminalCellPos, TerminalColor, TerminalRow, TerminalSelectionRange, TerminalSnapshot,
    TerminalSpan, TerminalTextStyle,
};
