use super::encode_terminal_key;

#[test]
fn maps_terminal_navigation_and_editing_keys() {
    for (key, shift, expected) in [
        ("enter", false, b"\r".as_slice()),
        ("backspace", false, b"\x7f"),
        ("up", false, b"\x1b[A"),
        ("delete", false, b"\x1b[3~"),
        ("pageup", false, b"\x1b[5~"),
        ("tab", false, b"\t"),
        ("tab", true, b"\x1b[Z"),
        ("space", false, b" "),
    ] {
        let bytes = encode_terminal_key(key, None, false, false, shift);
        assert_eq!(bytes.as_deref(), Some(expected));
    }
}

#[test]
fn option_arrows_jump_words_and_option_backspace_deletes_one() {
    let alt = |key| encode_terminal_key(key, None, false, true, false);
    assert_eq!(alt("left").as_deref(), Some(b"\x1bb".as_slice()));
    assert_eq!(alt("right").as_deref(), Some(b"\x1bf".as_slice()));
    assert_eq!(alt("backspace").as_deref(), Some(b"\x1b\x7f".as_slice()));
    assert_eq!(alt("delete").as_deref(), Some(b"\x1bd".as_slice()));
    assert_eq!(alt("up").as_deref(), Some(b"\x1b[1;3A".as_slice()));
}

#[test]
fn modified_navigation_keys_use_the_xterm_parameter() {
    for (key, control, alt, shift, expected) in [
        ("left", true, false, false, b"\x1b[1;5D".as_slice()),
        ("right", false, false, true, b"\x1b[1;2C"),
        ("left", false, true, true, b"\x1b[1;4D"),
        ("home", true, false, true, b"\x1b[1;6H"),
        ("end", true, true, true, b"\x1b[1;8F"),
    ] {
        let bytes = encode_terminal_key(key, None, control, alt, shift);
        assert_eq!(bytes.as_deref(), Some(expected), "{key}");
    }
    assert_eq!(
        encode_terminal_key("left", None, false, false, false).as_deref(),
        Some(b"\x1b[D".as_slice())
    );
}

#[test]
fn maps_control_letters_space_and_punctuation() {
    for (key, byte) in [
        ("space", 0x00),
        (" ", 0x00),
        ("@", 0x00),
        ("a", 0x01),
        ("Z", 0x1a),
        ("[", 0x1b),
        ("\\", 0x1c),
        ("]", 0x1d),
        ("^", 0x1e),
        ("_", 0x1f),
        ("/", 0x1f),
    ] {
        assert_eq!(
            encode_terminal_key(key, None, true, false, false),
            Some(vec![byte]),
            "Ctrl+{key}"
        );
    }
    // Ctrl+Space with a literal space key_char still sends NUL, not space.
    assert_eq!(
        encode_terminal_key("space", Some(" "), true, false, false),
        Some(vec![0x00])
    );
}

#[test]
fn ctrl_alt_control_keys_send_esc_plus_control_byte() {
    for (key, byte) in [
        ("a", 0x01),
        ("c", 0x03),
        ("Z", 0x1a),
        ("space", 0x00),
        ("@", 0x00),
        ("^", 0x1e),
        ("_", 0x1f),
        ("/", 0x1f),
    ] {
        assert_eq!(
            encode_terminal_key(key, None, true, true, false),
            Some(vec![0x1b, byte]),
            "Ctrl+Alt+{key}"
        );
    }
    // Even if the platform fills `key_char` with the unmodified letter or space, Ctrl+Alt still
    // emits ESC + control byte.
    assert_eq!(
        encode_terminal_key("a", Some("a"), true, true, false),
        Some(vec![0x1b, 0x01])
    );
    assert_eq!(
        encode_terminal_key("a", Some("\x01"), true, true, false),
        Some(vec![0x1b, 0x01])
    );
    assert_eq!(
        encode_terminal_key("space", Some(" "), true, true, false),
        Some(vec![0x1b, 0x00])
    );
}

#[test]
fn option_preserves_layout_text_on_macos_and_meta_for_unchanged_keys() {
    for (key, text) in [("l", "@"), ("5", "["), ("7", "|"), ("a", "ä")] {
        let expected = if cfg!(target_os = "macos") {
            text.to_owned()
        } else {
            format!("\x1b{text}")
        };
        assert_eq!(
            encode_terminal_key(key, Some(text), false, true, false),
            Some(expected.into_bytes())
        );
    }
    assert_eq!(
        encode_terminal_key("l", Some("l"), false, true, false),
        Some(b"\x1bl".to_vec())
    );
}

#[test]
fn preserves_utf8_text_and_altgr() {
    let text = Some("ä");
    assert_eq!(
        encode_terminal_key("a", text, false, false, false),
        Some("ä".as_bytes().to_vec())
    );
    // AltGr (Ctrl+Alt producing a composed character) keeps the composed UTF-8 text.
    assert_eq!(
        encode_terminal_key("a", text, true, true, false),
        Some("ä".as_bytes().to_vec())
    );
    assert_eq!(
        encode_terminal_key("a", Some(""), false, false, false),
        None
    );
}
