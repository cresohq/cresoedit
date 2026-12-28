use creso_kit::{Keystroke, Modifiers, OperatingSystem};

use super::{KeyStyle, captured_binding, format_binding, resolve_binding, same_binding};
use crate::actions::SHORTCUT_SPECS;

const STYLES: [KeyStyle; 3] = [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper];

#[test]
fn the_main_modifier_follows_the_style() {
    for (binding, mac, ctrl, sup) in [
        ("secondary-s", "cmd-s", "ctrl-s", "super-s"),
        (
            "cmd-shift-p",
            "cmd-shift-p",
            "ctrl-shift-p",
            "super-shift-p",
        ),
        ("alt-secondary-[", "alt-cmd-[", "alt-ctrl-[", "alt-super-["),
        (
            "secondary-k secondary-0",
            "cmd-k cmd-0",
            "ctrl-k ctrl-0",
            "super-k super-0",
        ),
        ("secondary--", "cmd--", "ctrl--", "super--"),
        ("ctrl-tab", "ctrl-tab", "ctrl-tab", "ctrl-tab"),
        ("super-k", "super-k", "super-k", "super-k"),
        ("win-k", "super-k", "super-k", "super-k"),
        ("alt-z", "alt-z", "alt-z", "alt-z"),
        ("f12", "f12", "f12", "f12"),
        ("-", "-", "-", "-"),
        ("", "", "", ""),
        ("  secondary-s  ", "cmd-s", "ctrl-s", "super-s"),
    ] {
        assert_eq!(resolve_binding(binding, KeyStyle::Mac), mac, "{binding}");
        assert_eq!(
            resolve_binding(binding, KeyStyle::LinuxCtrl),
            ctrl,
            "{binding}"
        );
        assert_eq!(
            resolve_binding(binding, KeyStyle::LinuxSuper),
            sup,
            "{binding}"
        );
    }
}

#[test]
fn a_modifier_is_not_repeated() {
    assert_eq!(
        resolve_binding("secondary-ctrl-g", KeyStyle::LinuxCtrl),
        "ctrl-g"
    );
    assert_eq!(
        resolve_binding("secondary-ctrl-g", KeyStyle::LinuxSuper),
        "super-ctrl-g"
    );
    assert_eq!(
        resolve_binding("Control-Option-x", KeyStyle::Mac),
        "ctrl-alt-x"
    );
}

/// On macOS the resolved defaults are exactly the keystrokes GPUI parsed from the catalog before.
#[test]
fn mac_defaults_resolve_to_the_keystrokes_gpui_reads_itself()
-> Result<(), Box<dyn std::error::Error>> {
    let os = OperatingSystem::Mac;
    for (spec, default) in SHORTCUT_SPECS
        .iter()
        .flat_map(|spec| spec.default_keys.iter().map(move |key| (spec, *key)))
    {
        let resolved = resolve_binding(default, KeyStyle::Mac);
        let written: Vec<&str> = default.split_whitespace().collect();
        let resolved: Vec<&str> = resolved.split_whitespace().collect();
        assert_eq!(written.len(), resolved.len(), "{}", spec.id);
        for (written, resolved) in written.into_iter().zip(resolved) {
            assert_eq!(
                Keystroke::parse_with_os(written, os)?,
                Keystroke::parse_with_os(resolved, os)?,
                "{}",
                spec.id
            );
        }
    }
    Ok(())
}

#[test]
fn every_default_parses_in_every_style() {
    for style in STYLES {
        for spec in SHORTCUT_SPECS {
            for default in crate::actions::default_keys(spec, style) {
                let key = resolve_binding(default, style);
                for keystroke in key.split_whitespace() {
                    assert!(
                        Keystroke::parse_with_os(keystroke, OperatingSystem::Linux).is_ok(),
                        "invalid default keystroke for {} under {style:?}: {key}",
                        spec.id
                    );
                    assert!(!keystroke.contains("secondary"), "{key}");
                    assert_eq!(
                        keystroke.contains("cmd"),
                        style == KeyStyle::Mac && default.contains("secondary"),
                        "{key}"
                    );
                }
            }
        }
    }
}

#[test]
fn spellings_of_the_same_keystrokes_are_equal() {
    for style in STYLES {
        assert!(same_binding("cmd-shift-s", "shift-secondary-s", style));
        assert!(same_binding(
            " secondary-k secondary-0 ",
            "cmd-k cmd-0",
            style
        ));
        assert!(!same_binding("secondary-s", "secondary-shift-s", style));
        assert!(!same_binding(
            "secondary-k",
            "secondary-k secondary-0",
            style
        ));
        assert!(same_binding("", "  ", style));
        assert!(!same_binding("", "secondary-s", style));
    }
    assert!(same_binding("ctrl-s", "secondary-s", KeyStyle::LinuxCtrl));
    assert!(!same_binding("ctrl-s", "secondary-s", KeyStyle::Mac));
    assert!(!same_binding("ctrl-s", "secondary-s", KeyStyle::LinuxSuper));
}

#[test]
fn mac_labels_are_glyphs() {
    let mac = |binding| format_binding(binding, KeyStyle::Mac);
    assert_eq!(mac("cmd-shift-p"), "⌘⇧P");
    assert_eq!(mac("secondary-shift-p"), "⌘⇧P");
    assert_eq!(mac("alt-up"), "⌥↑");
    assert_eq!(mac("cmd--"), "⌘-");
    assert_eq!(mac(""), "Unbound");
    assert_eq!(mac("cmd-k cmd-0"), "⌘K ⌘0");
    assert_eq!(mac("alt-cmd-["), "⌥⌘[");
    assert_eq!(mac("alt-secondary-["), "⌥⌘[");
    assert_eq!(mac("secondary-ctrl-g"), "⌘⌃G");
    assert_eq!(mac("secondary-backspace"), "⌘⌫");
    assert_eq!(mac("ctrl-tab"), "⌃⇥");
    assert_eq!(mac("enter"), "↩");
    assert_eq!(mac("f12"), "F12");
}

#[test]
fn linux_labels_are_words_in_a_fixed_order() {
    let ctrl = |binding| format_binding(binding, KeyStyle::LinuxCtrl);
    let sup = |binding| format_binding(binding, KeyStyle::LinuxSuper);
    assert_eq!(ctrl("secondary-shift-p"), "Ctrl+Shift+P");
    assert_eq!(sup("secondary-shift-p"), "Super+Shift+P");
    assert_eq!(ctrl("cmd-shift-p"), "Ctrl+Shift+P");
    assert_eq!(sup("cmd-shift-p"), "Super+Shift+P");
    assert_eq!(ctrl("alt-up"), "Alt+↑");
    assert_eq!(ctrl("shift-alt-secondary-x"), "Ctrl+Alt+Shift+X");
    assert_eq!(sup("ctrl-secondary-f"), "Ctrl+Super+F");
    assert_eq!(ctrl("secondary--"), "Ctrl+-");
    assert_eq!(ctrl("secondary-k secondary-0"), "Ctrl+K Ctrl+0");
    assert_eq!(ctrl("secondary-backspace"), "Ctrl+Backspace");
    assert_eq!(ctrl("ctrl-pagedown"), "Ctrl+PgDn");
    assert_eq!(ctrl("enter"), "Enter");
    assert_eq!(ctrl("f11"), "F11");
    assert_eq!(ctrl("super-k"), "Super+K");
    assert_eq!(ctrl(""), "Unbound");
    assert_eq!(sup("  "), "Unbound");
}

fn pressed(modifiers: Modifiers, key: &str) -> Keystroke {
    Keystroke {
        modifiers,
        key: key.to_owned(),
        key_char: None,
    }
}

#[test]
fn captured_keystrokes_round_trip_to_the_keys_that_were_pressed() {
    let platform_shift = Modifiers {
        platform: true,
        shift: true,
        ..Modifiers::none()
    };
    let control = Modifiers {
        control: true,
        ..Modifiers::none()
    };
    for (style, platform_key, control_key) in [
        (KeyStyle::Mac, "cmd-shift-k", "ctrl-k"),
        (KeyStyle::LinuxSuper, "cmd-shift-k", "ctrl-k"),
        // `cmd` would mean Ctrl here, so the Super key is written as `super`.
        (KeyStyle::LinuxCtrl, "super-shift-k", "ctrl-k"),
    ] {
        let captured = captured_binding(&pressed(platform_shift, "k"), style);
        assert_eq!(captured.as_deref(), Some(platform_key), "{style:?}");
        let captured = captured_binding(&pressed(control, "K"), style);
        assert_eq!(captured.as_deref(), Some(control_key), "{style:?}");
    }
    // What was pressed is what gets bound.
    assert_eq!(
        resolve_binding("super-shift-k", KeyStyle::LinuxCtrl),
        "super-shift-k"
    );
    assert_eq!(
        resolve_binding("cmd-shift-k", KeyStyle::LinuxSuper),
        "super-shift-k"
    );

    let bare = pressed(
        Modifiers {
            platform: true,
            ..Modifiers::none()
        },
        "platform",
    );
    for style in STYLES {
        assert_eq!(captured_binding(&bare, style), None);
    }
}
