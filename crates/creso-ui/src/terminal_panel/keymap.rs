/// Encodes a key as raw PTY escape sequences or UTF-8 input bytes.
pub(super) fn encode_terminal_key(
    key: &str,
    key_char: Option<&str>,
    control: bool,
    alt: bool,
    shift: bool,
) -> Option<Vec<u8>> {
    // Ctrl+A..Z control codes (`0x01..=0x1a`)
    if control
        && !alt
        && key.len() == 1
        && let Some(byte) = key.as_bytes().first().copied()
    {
        let lower = byte.to_ascii_lowercase();
        if lower.is_ascii_lowercase() {
            return Some(vec![lower - b'a' + 1]);
        }
        if byte == b'[' {
            return Some(vec![0x1b]);
        }
        if byte == b'\\' {
            return Some(vec![0x1c]);
        }
        if byte == b']' {
            return Some(vec![0x1d]);
        }
    }

    match key {
        "enter" => return Some(vec![b'\r']),
        "backspace" => return Some(vec![0x7f]),
        "tab" => {
            return Some(if shift {
                b"\x1b[Z".to_vec()
            } else {
                vec![b'\t']
            });
        }
        "escape" => return Some(vec![0x1b]),
        "up" => return Some(b"\x1b[A".to_vec()),
        "down" => return Some(b"\x1b[B".to_vec()),
        "right" => return Some(b"\x1b[C".to_vec()),
        "left" => return Some(b"\x1b[D".to_vec()),
        "home" => return Some(b"\x1b[H".to_vec()),
        "end" => return Some(b"\x1b[F".to_vec()),
        "delete" => return Some(b"\x1b[3~".to_vec()),
        "pageup" => return Some(b"\x1b[5~".to_vec()),
        "pagedown" => return Some(b"\x1b[6~".to_vec()),
        "space" => return Some(vec![b' ']),
        _ => {}
    }

    if let Some(ch) = key_char
        && !ch.is_empty()
    {
        if alt && !control {
            let mut out = Vec::with_capacity(1 + ch.len());
            out.push(0x1b);
            out.extend_from_slice(ch.as_bytes());
            return Some(out);
        }
        return Some(ch.as_bytes().to_vec());
    }

    None
}

#[cfg(test)]
mod tests {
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
        ] {
            let bytes = encode_terminal_key(key, None, false, false, shift);
            assert_eq!(bytes.as_deref(), Some(expected));
        }
    }

    #[test]
    fn maps_control_letters_and_punctuation() {
        for (key, byte) in [("a", 1), ("Z", 26), ("[", 27), ("\\", 28), ("]", 29)] {
            assert_eq!(
                encode_terminal_key(key, None, true, false, false),
                Some(vec![byte])
            );
        }
        assert_eq!(encode_terminal_key("c", None, true, true, false), None);
    }

    #[test]
    fn preserves_utf8_text_and_prefixes_alt_without_control() {
        let text = Some("ä");
        assert_eq!(
            encode_terminal_key("a", text, false, false, false),
            Some("ä".as_bytes().to_vec())
        );
        assert_eq!(
            encode_terminal_key("a", text, false, true, false),
            Some("\x1bä".as_bytes().to_vec())
        );
        assert_eq!(
            encode_terminal_key("a", text, true, true, false),
            Some("ä".as_bytes().to_vec())
        );
        assert_eq!(
            encode_terminal_key("a", Some(""), false, false, false),
            None
        );
    }
}
