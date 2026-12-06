//! Key presses the terminal panel handles itself instead of sending them to the shell.

use gpui_kit::Modifiers;

use crate::actions::KeyStyle;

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
/// the shell: C copies, V pastes, K clears. With Ctrl as the main modifier the shell keeps every
/// plain Ctrl key (Ctrl+C stays SIGINT), so copy and paste are Ctrl+Shift+C / Ctrl+Shift+V as in
/// other Linux terminals.
pub(super) fn terminal_command(
    key: &str,
    modifiers: Modifiers,
    style: KeyStyle,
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
    if style == KeyStyle::LinuxCtrl && modifiers.control && modifiers.shift && !modifiers.alt {
        if is("c") {
            return Some(TerminalCommand::Copy);
        }
        if is("v") {
            return Some(TerminalCommand::Paste);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use gpui_kit::Modifiers;

    use super::{TerminalCommand, terminal_command};
    use crate::actions::KeyStyle;

    const NONE: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };
    const PLATFORM: Modifiers = Modifiers {
        platform: true,
        ..NONE
    };
    const CTRL: Modifiers = Modifiers {
        control: true,
        ..NONE
    };
    const CTRL_SHIFT: Modifiers = Modifiers {
        shift: true,
        ..CTRL
    };

    #[test]
    fn cmd_or_super_never_reaches_the_shell_in_the_mac_layout() {
        for style in [KeyStyle::Mac, KeyStyle::LinuxSuper] {
            let command = |key| terminal_command(key, PLATFORM, style);
            assert_eq!(command("c"), Some(TerminalCommand::Copy));
            assert_eq!(command("v"), Some(TerminalCommand::Paste));
            assert_eq!(command("k"), Some(TerminalCommand::Clear));
            assert_eq!(command("w"), Some(TerminalCommand::Ignore));
            // Cmd+Ctrl+C and Cmd+Alt+C are not Copy.
            let with_ctrl = Modifiers {
                control: true,
                ..PLATFORM
            };
            let with_alt = Modifiers {
                alt: true,
                ..PLATFORM
            };
            for other in [with_ctrl, with_alt] {
                assert_eq!(
                    terminal_command("c", other, style),
                    Some(TerminalCommand::Ignore)
                );
            }
            // Ctrl keys belong to the shell, with or without Shift.
            assert_eq!(terminal_command("c", CTRL, style), None);
            assert_eq!(terminal_command("c", CTRL_SHIFT, style), None);
            assert_eq!(terminal_command("a", NONE, style), None);
        }
    }

    #[test]
    fn ctrl_style_copies_and_pastes_with_ctrl_shift() {
        let command = |key, modifiers| terminal_command(key, modifiers, KeyStyle::LinuxCtrl);
        assert_eq!(command("c", CTRL_SHIFT), Some(TerminalCommand::Copy));
        assert_eq!(command("C", CTRL_SHIFT), Some(TerminalCommand::Copy));
        assert_eq!(command("v", CTRL_SHIFT), Some(TerminalCommand::Paste));
        // Other Ctrl+Shift keys and Ctrl+Shift+Alt+C go on to the shell or the app.
        assert_eq!(command("k", CTRL_SHIFT), None);
        let with_alt = Modifiers {
            alt: true,
            ..CTRL_SHIFT
        };
        assert_eq!(command("c", with_alt), None);
    }

    #[test]
    fn ctrl_style_leaves_plain_ctrl_keys_to_the_shell() {
        let command = |key, modifiers| terminal_command(key, modifiers, KeyStyle::LinuxCtrl);
        for key in ["c", "v", "k", "d", "z", "l"] {
            assert_eq!(command(key, CTRL), None, "{key}");
        }
        assert_eq!(command("a", NONE), None);
        // The Super key is the desktop's: never typed into the shell.
        for key in ["c", "v", "k", "x"] {
            assert_eq!(
                command(key, PLATFORM),
                Some(TerminalCommand::Ignore),
                "{key}"
            );
        }
    }
}
