use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use proptest::prelude::*;

use super::{ConsoleKey, Keys, code};

const NONE: KeyModifiers = KeyModifiers::NONE;
const CONTROL: KeyModifiers = KeyModifiers::CONTROL;

fn down(code: u16, unit: u16) -> ConsoleKey {
    ConsoleKey {
        is_down: true,
        repeat: 1,
        code,
        unit,
        ..ConsoleKey::default()
    }
}

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

fn events(keys: impl IntoIterator<Item = ConsoleKey>) -> Vec<Event> {
    let mut read = Keys::default();
    for key in keys {
        read.add(key);
    }
    read.take()
}

/// `text` as Windows Terminal sends a paste: every unit pressed and released, a line break as
/// Enter.
fn paste(text: &str) -> Vec<ConsoleKey> {
    let units = text.encode_utf16();
    let pressed = units.map(|unit| match unit {
        0x0A => down(code::RETURN, 0x0D),
        0x09 => down(code::TAB, 0x09),
        unit => down(0, unit),
    });
    pressed
        .flat_map(|key| {
            let up = ConsoleKey {
                is_down: false,
                ..key
            };
            [key, up]
        })
        .collect()
}

#[test]
fn a_key_means_what_was_typed() {
    let with = |key: ConsoleKey, control, alt, shift| ConsoleKey {
        shift,
        control,
        alt,
        ..key
    };
    for (name, typed, expected) in [
        ("a", down(0x41, 0x61), key(KeyCode::Char('a'), NONE)),
        ("ä", down(0xDE, 0xE4), key(KeyCode::Char('ä'), NONE)),
        (
            "A",
            with(down(0x41, 0x41), false, false, true),
            key(KeyCode::Char('A'), KeyModifiers::SHIFT),
        ),
        (
            "AltGr+Q",
            with(down(0x51, 0x40), true, true, false),
            key(KeyCode::Char('@'), NONE),
        ),
        (
            "Ctrl+C",
            with(down(0x43, 3), true, false, false),
            key(KeyCode::Char('c'), CONTROL),
        ),
        (
            "Alt+X",
            with(down(0x58, 0x78), false, true, false),
            key(KeyCode::Char('x'), KeyModifiers::ALT),
        ),
        (
            "Shift+Enter",
            with(down(code::RETURN, 0x0D), false, false, true),
            key(KeyCode::Enter, KeyModifiers::SHIFT),
        ),
        (
            "Shift+Tab",
            with(down(code::TAB, 0x09), false, false, true),
            key(KeyCode::BackTab, KeyModifiers::SHIFT),
        ),
        ("Esc", down(code::ESCAPE, 0x1B), key(KeyCode::Esc, NONE)),
        ("F12", down(0x7B, 0), key(KeyCode::F(12), NONE)),
    ] {
        assert_eq!(events([typed]), [expected], "{name}");
    }
    let released = ConsoleKey {
        is_down: false,
        ..down(0x41, 0x61)
    };
    for (name, typed) in [
        ("a released key", released),
        ("Shift alone", down(code::SHIFT, 0)),
        ("a dead key", down(0xDC, 0)),
        (
            "Ctrl+Alt without a character",
            with(down(0x4B, 0), false, true, false),
        ),
    ] {
        assert_eq!(events([typed]), [], "{name}");
    }
}

#[test]
fn a_held_key_counts_as_often_as_it_was_pressed() {
    let held = ConsoleKey {
        repeat: 4,
        ..down(code::BACK, 8)
    };
    assert_eq!(events([held]).len(), 4);
}

#[test]
fn a_character_typed_by_its_number_comes_once() {
    let digit = |code| ConsoleKey {
        alt: true,
        ..down(code, 0)
    };
    let released = ConsoleKey {
        is_down: false,
        ..down(code::ALT, 0xDF)
    };
    let typed = [digit(0x62), digit(0x62), digit(0x65), released];
    assert_eq!(events(typed), [key(KeyCode::Char('ß'), NONE)]);
}

#[test]
fn a_few_fast_keys_are_not_a_paste() {
    // Somebody who hits two keys at once, and commands of a shortcut tool.
    let two = [down(0x59, 0x79), down(code::RETURN, 0x0D)];
    assert_eq!(
        events(two),
        [key(KeyCode::Char('y'), NONE), key(KeyCode::Enter, NONE)]
    );
    let ups = [down(code::UP, 0); 5];
    assert_eq!(events(ups).len(), 5);
}

#[test]
fn a_key_after_a_paste_stays_a_key() {
    let mut typed = paste("one\ntwo");
    let mut keys = Keys::default();
    for (key, is_paste) in typed.iter().step_by(2).zip([false, false, true, true]) {
        keys.add(*key);
        assert_eq!(keys.is_paste(), is_paste);
    }
    typed.push(down(code::ESCAPE, 0x1B));
    assert_eq!(
        events(typed),
        [Event::Paste("one\ntwo".into()), key(KeyCode::Esc, NONE)]
    );
}

#[test]
fn the_halves_of_an_emoji_may_come_in_two_batches() {
    let mut keys = Keys::default();
    let sent = paste("🦀");
    let (first, second) = sent.split_at(2);
    for key in first {
        keys.add(*key);
    }
    assert!(keys.is_empty());
    assert_eq!(keys.take(), []);
    for key in second {
        keys.add(*key);
    }
    assert_eq!(keys.take(), [key(KeyCode::Char('🦀'), NONE)]);
}

proptest! {
    #[test]
    fn a_pasted_text_arrives_as_it_is(text in "[a-zA-Zäß€@{}\t\n 🦀日👩‍💻]{3,60}") {
        prop_assert_eq!(events(paste(&text)), vec![Event::Paste(text)]);
    }
}
