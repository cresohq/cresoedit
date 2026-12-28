//! Key presses the terminal panel handles itself instead of sending them to the shell.

use creso_kit::Modifiers;

use creso_ui_shared::actions::KeyStyle;

/// What a key press means to the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TerminalCommand {
    /// Copy the selection.
    Copy,
    /// Paste the clipboard into the shell.
    Paste,
    /// Clear the screen and the scrollback.
    Clear,
    /// A shortcut of the app or the desktop: nothing is sent to the shell.
    Ignore,
}

/// The panel's own meaning of a key press under `style`, or `None` when the key belongs to the
/// shell.
///
/// With Cmd (macOS) or Super (macOS layout on Linux) as the main modifier, that key never reaches
/// the shell: C copies, V pastes, K clears. With Ctrl as the main modifier, Ctrl+Shift+C /
/// Ctrl+Shift+V and Ctrl+Insert / Shift+Insert copy and paste, Ctrl+V pastes (also supporting
/// desktops like Omarchy whose universal paste sends Ctrl+V), and Ctrl+C copies while text is
/// selected while sending SIGINT when nothing is selected.
pub(super) fn terminal_command(
    key: &str,
    modifiers: Modifiers,
    style: KeyStyle,
    has_selection: bool,
) -> Option<TerminalCommand> {
    let is = |name: &str| key.eq_ignore_ascii_case(name);
    if modifiers.platform {
        if style == KeyStyle::LinuxCtrl {
            return Some(TerminalCommand::Ignore);
        }
        return Some(if is("c") && !modifiers.alt && !modifiers.control {
            TerminalCommand::Copy
        } else if is("v") {
            TerminalCommand::Paste
        } else if is("k") {
            TerminalCommand::Clear
        } else {
            TerminalCommand::Ignore
        });
    }
    if style == KeyStyle::LinuxCtrl && !modifiers.alt {
        if modifiers.control && modifiers.shift {
            if is("c") {
                return Some(TerminalCommand::Copy);
            }
            if is("v") {
                return Some(TerminalCommand::Paste);
            }
        } else if modifiers.control && !modifiers.shift {
            if (is("c") && has_selection) || is("insert") {
                return Some(TerminalCommand::Copy);
            }
            if is("v") {
                return Some(TerminalCommand::Paste);
            }
        } else if !modifiers.control && modifiers.shift && is("insert") {
            return Some(TerminalCommand::Paste);
        }
    }
    None
}

#[cfg(test)]
mod tests;
