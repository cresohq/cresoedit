use super::*;

use TerminalMouseButton::{Left, Middle, Right, WheelDown, WheelUp};
use TerminalMouseEventKind::{Motion, Press, Release};

fn modes(mouse_mode: MouseMode, mouse_encoding: MouseEncoding) -> TerminalInputModes {
    TerminalInputModes {
        mouse_mode,
        mouse_encoding,
        ..TerminalInputModes::default()
    }
}

fn event(kind: TerminalMouseEventKind, row: u16, col: u16) -> TerminalMouseEvent {
    TerminalMouseEvent {
        kind,
        cell: TerminalCellPos::new(row, col),
        modifiers: MouseModifiers::default(),
    }
}

fn with_mods(
    mut ev: TerminalMouseEvent,
    shift: bool,
    alt: bool,
    control: bool,
) -> TerminalMouseEvent {
    ev.modifiers = MouseModifiers {
        shift,
        alt,
        control,
    };
    ev
}

fn sgr(kind: TerminalMouseEventKind, mode: MouseMode) -> Option<String> {
    encode_mouse(event(kind, 4, 9), modes(mode, MouseEncoding::Sgr))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

#[test]
fn off_mode_sends_nothing() {
    for kind in [
        Press(Left),
        Release(Left),
        Motion(None),
        Motion(Some(Left)),
        Press(WheelUp),
    ] {
        assert_eq!(sgr(kind, MouseMode::Off), None);
        assert_eq!(
            encode_mouse(
                event(kind, 0, 0),
                modes(MouseMode::Off, MouseEncoding::Default)
            ),
            None
        );
    }
}

#[test]
fn x10_sends_presses_only_without_modifiers() {
    let m = modes(MouseMode::Press, MouseEncoding::Default);
    let press = with_mods(event(Press(Left), 0, 0), true, true, true);
    assert_eq!(encode_mouse(press, m), Some(b"\x1b[M !!".to_vec()));
    assert_eq!(encode_mouse(event(Release(Left), 0, 0), m), None);
    assert_eq!(encode_mouse(event(Motion(Some(Left)), 0, 0), m), None);
    assert_eq!(encode_mouse(event(Motion(None), 0, 0), m), None);
    assert_eq!(
        encode_mouse(event(Press(WheelUp), 0, 0), m),
        Some(b"\x1b[M`!!".to_vec())
    );
}

#[test]
fn normal_mode_sends_presses_and_releases_but_no_motion() {
    let mode = MouseMode::PressRelease;
    assert_eq!(sgr(Press(Left), mode).as_deref(), Some("\x1b[<0;10;5M"));
    assert_eq!(sgr(Press(Middle), mode).as_deref(), Some("\x1b[<1;10;5M"));
    assert_eq!(sgr(Press(Right), mode).as_deref(), Some("\x1b[<2;10;5M"));
    assert_eq!(sgr(Release(Right), mode).as_deref(), Some("\x1b[<2;10;5m"));
    assert_eq!(sgr(Motion(Some(Left)), mode), None);
    assert_eq!(sgr(Motion(None), mode), None);
}

#[test]
fn button_event_mode_sends_drags_but_not_hover() {
    let mode = MouseMode::ButtonMotion;
    assert_eq!(
        sgr(Motion(Some(Left)), mode).as_deref(),
        Some("\x1b[<32;10;5M")
    );
    assert_eq!(
        sgr(Motion(Some(Right)), mode).as_deref(),
        Some("\x1b[<34;10;5M")
    );
    assert_eq!(sgr(Motion(None), mode), None);
    assert_eq!(sgr(Release(Left), mode).as_deref(), Some("\x1b[<0;10;5m"));
}

#[test]
fn any_event_mode_sends_hover_moves() {
    let mode = MouseMode::AnyMotion;
    assert_eq!(sgr(Motion(None), mode).as_deref(), Some("\x1b[<35;10;5M"));
    assert_eq!(
        sgr(Motion(Some(Middle)), mode).as_deref(),
        Some("\x1b[<33;10;5M")
    );
}

#[test]
fn wheel_steps_are_presses_without_release() {
    for mode in [
        MouseMode::PressRelease,
        MouseMode::ButtonMotion,
        MouseMode::AnyMotion,
    ] {
        assert_eq!(sgr(Press(WheelUp), mode).as_deref(), Some("\x1b[<64;10;5M"));
        assert_eq!(
            sgr(Press(WheelDown), mode).as_deref(),
            Some("\x1b[<65;10;5M")
        );
        assert_eq!(sgr(Release(WheelUp), mode), None);
    }
}

#[test]
fn modifiers_add_xterm_bits() {
    let m = modes(MouseMode::PressRelease, MouseEncoding::Sgr);
    let cases = [
        ((true, false, false), "\x1b[<4;1;1M"),
        ((false, true, false), "\x1b[<8;1;1M"),
        ((false, false, true), "\x1b[<16;1;1M"),
        ((true, true, true), "\x1b[<28;1;1M"),
    ];
    for ((shift, alt, control), expected) in cases {
        let ev = with_mods(event(Press(Left), 0, 0), shift, alt, control);
        assert_eq!(encode_mouse(ev, m), Some(expected.as_bytes().to_vec()));
    }
    let wheel = with_mods(event(Press(WheelDown), 0, 0), false, false, true);
    assert_eq!(encode_mouse(wheel, m), Some(b"\x1b[<81;1;1M".to_vec()));
    let drag = with_mods(event(Motion(Some(Left)), 0, 0), false, true, false);
    assert_eq!(
        encode_mouse(drag, modes(MouseMode::ButtonMotion, MouseEncoding::Sgr)),
        Some(b"\x1b[<40;1;1M".to_vec())
    );
}

#[test]
fn default_encoding_uses_offset_bytes_and_generic_release() {
    let m = modes(MouseMode::AnyMotion, MouseEncoding::Default);
    // Button 0, column 10, row 5 → 32, 42, 37.
    assert_eq!(
        encode_mouse(event(Press(Left), 4, 9), m),
        Some(vec![0x1b, b'[', b'M', 32, 42, 37])
    );
    // Releases report button 3 whichever button it was.
    assert_eq!(
        encode_mouse(event(Release(Right), 4, 9), m),
        Some(vec![0x1b, b'[', b'M', 35, 42, 37])
    );
    let ctrl_release = with_mods(event(Release(Left), 0, 0), false, false, true);
    assert_eq!(
        encode_mouse(ctrl_release, m),
        Some(vec![0x1b, b'[', b'M', 32 + 3 + 16, 33, 33])
    );
    assert_eq!(
        encode_mouse(event(Motion(None), 0, 0), m),
        Some(vec![0x1b, b'[', b'M', 32 + 35, 33, 33])
    );
}

#[test]
fn default_encoding_drops_cells_beyond_223() {
    let m = modes(MouseMode::PressRelease, MouseEncoding::Default);
    assert_eq!(
        encode_mouse(event(Press(Left), 0, 222), m),
        Some(vec![0x1b, b'[', b'M', 32, 255, 33])
    );
    assert_eq!(encode_mouse(event(Press(Left), 0, 223), m), None);
    assert_eq!(encode_mouse(event(Press(Left), 300, 0), m), None);
}

#[test]
fn utf8_encoding_extends_the_coordinate_range() {
    let m = modes(MouseMode::PressRelease, MouseEncoding::Utf8);
    assert_eq!(
        encode_mouse(event(Press(Left), 0, 0), m),
        Some(b"\x1b[M !!".to_vec())
    );
    // Column index 300 → 300 + 1 + 32 = 333 = U+014D, two UTF-8 bytes.
    let mut expected = b"\x1b[M ".to_vec();
    expected.extend_from_slice("\u{14d}".as_bytes());
    expected.push(b'!');
    assert_eq!(encode_mouse(event(Press(Left), 0, 300), m), Some(expected));
    assert_eq!(
        encode_mouse(event(Release(Left), 0, 0), m),
        Some(b"\x1b[M#!!".to_vec())
    );
    assert_eq!(
        encode_mouse(event(Press(Left), 0, 2014), m).map(|_| ()),
        Some(())
    );
    assert_eq!(encode_mouse(event(Press(Left), 0, 2015), m), None);
}

#[test]
fn sgr_encoding_has_no_coordinate_limit() {
    let m = modes(MouseMode::PressRelease, MouseEncoding::Sgr);
    assert_eq!(
        encode_mouse(event(Press(Left), 999, 4999), m),
        Some(b"\x1b[<0;5000;1000M".to_vec())
    );
}

#[test]
fn mode_predicates() {
    let off = TerminalInputModes::default();
    assert!(!off.reports_mouse());
    assert!(!off.reports_motion(true));
    assert!(!off.wheel_sends_arrows());

    let less = TerminalInputModes {
        alternate_screen: true,
        ..off
    };
    assert!(less.wheel_sends_arrows());

    let vim = TerminalInputModes {
        mouse_mode: MouseMode::PressRelease,
        alternate_screen: true,
        ..off
    };
    assert!(vim.reports_mouse());
    assert!(!vim.wheel_sends_arrows());
    assert!(!vim.reports_motion(true));

    let drag = modes(MouseMode::ButtonMotion, MouseEncoding::Sgr);
    assert!(drag.reports_motion(true));
    assert!(!drag.reports_motion(false));
    assert!(modes(MouseMode::AnyMotion, MouseEncoding::Sgr).reports_motion(false));
}

#[test]
fn wheel_arrows_follow_cursor_key_mode() {
    assert_eq!(encode_wheel_arrows(0, false), Vec::<u8>::new());
    assert_eq!(encode_wheel_arrows(2, false), b"\x1b[A\x1b[A".to_vec());
    assert_eq!(encode_wheel_arrows(-1, false), b"\x1b[B".to_vec());
    assert_eq!(encode_wheel_arrows(1, true), b"\x1bOA".to_vec());
    assert_eq!(
        encode_wheel_arrows(-3, true),
        b"\x1bOB\x1bOB\x1bOB".to_vec()
    );
}
