use creso_kit::Modifiers;

use super::{TerminalCommand, terminal_command};
use creso_ui_shared::actions::KeyStyle;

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
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..CTRL
};

#[test]
fn cmd_or_super_never_reaches_the_shell_in_the_mac_layout() {
    for style in [KeyStyle::Mac, KeyStyle::LinuxSuper] {
        let command = |key| terminal_command(key, PLATFORM, style, false);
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
                terminal_command("c", other, style, true),
                Some(TerminalCommand::Ignore)
            );
        }
        // Ctrl keys belong to the shell, with or without Shift.
        assert_eq!(terminal_command("c", CTRL, style, true), None);
        assert_eq!(terminal_command("c", CTRL_SHIFT, style, true), None);
        assert_eq!(terminal_command("a", NONE, style, false), None);
    }
}

#[test]
fn ctrl_style_supports_ctrl_shift_insert_and_smart_ctrl_copy_paste() {
    let command = |key, modifiers, sel| terminal_command(key, modifiers, KeyStyle::LinuxCtrl, sel);
    assert_eq!(command("c", CTRL_SHIFT, false), Some(TerminalCommand::Copy));
    assert_eq!(command("C", CTRL_SHIFT, false), Some(TerminalCommand::Copy));
    assert_eq!(
        command("v", CTRL_SHIFT, false),
        Some(TerminalCommand::Paste)
    );
    assert_eq!(command("insert", CTRL, false), Some(TerminalCommand::Copy));
    assert_eq!(
        command("insert", SHIFT, false),
        Some(TerminalCommand::Paste)
    );
    assert_eq!(command("v", CTRL, false), Some(TerminalCommand::Paste));
    assert_eq!(command("c", CTRL, true), Some(TerminalCommand::Copy));
    assert_eq!(command("c", CTRL, false), None);
    // Other Ctrl+Shift keys and Ctrl+Shift+Alt+C go on to the shell or the app.
    assert_eq!(command("k", CTRL_SHIFT, false), None);
    let with_alt = Modifiers {
        alt: true,
        ..CTRL_SHIFT
    };
    assert_eq!(command("c", with_alt, true), None);
}

#[test]
fn ctrl_style_leaves_other_plain_ctrl_keys_to_the_shell() {
    let command = |key, modifiers| terminal_command(key, modifiers, KeyStyle::LinuxCtrl, false);
    for key in ["c", "k", "d", "z", "l"] {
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
