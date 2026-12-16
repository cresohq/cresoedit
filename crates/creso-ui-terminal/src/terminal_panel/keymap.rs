/// Encodes a key as raw PTY escape sequences or UTF-8 input bytes.
pub(super) fn encode_terminal_key(
    key: &str,
    key_char: Option<&str>,
    control: bool,
    alt: bool,
    shift: bool,
) -> Option<Vec<u8>> {
    // AltGr (Ctrl+Alt on some layouts) produces a composed character that differs from `key`.
    let is_altgr_text = control
        && alt
        && key_char.is_some_and(|ch| {
            !ch.is_empty()
                && ch != " "
                && !ch.chars().any(char::is_control)
                && !ch.eq_ignore_ascii_case(key)
        });
    if control
        && !is_altgr_text
        && let Some(ctrl_byte) = control_byte(key)
    {
        return Some(if alt {
            vec![0x1b, ctrl_byte]
        } else {
            vec![ctrl_byte]
        });
    }

    if let Some(bytes) = encode_modified_navigation(key, control, alt, shift) {
        return Some(bytes);
    }

    match key {
        "enter" => return Some(vec![b'\r']),
        "backspace" => return Some(if alt { vec![0x1b, 0x7f] } else { vec![0x7f] }),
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
        "delete" => {
            return Some(if alt {
                b"\x1bd".to_vec()
            } else {
                b"\x1b[3~".to_vec()
            });
        }
        "pageup" => return Some(b"\x1b[5~".to_vec()),
        "pagedown" => return Some(b"\x1b[6~".to_vec()),
        "space" => return Some(vec![b' ']),
        _ => {}
    }

    if let Some(ch) = key_char
        && !ch.is_empty()
    {
        // macOS supplies the text produced by Option separately from the base key.
        if alt && !control && (!cfg!(target_os = "macos") || ch.eq_ignore_ascii_case(key)) {
            let mut out = Vec::with_capacity(1 + ch.len());
            out.push(0x1b);
            out.extend_from_slice(ch.as_bytes());
            return Some(out);
        }
        return Some(ch.as_bytes().to_vec());
    }

    None
}

/// Arrow, Home and End keys pressed with modifiers.
///
/// Alt+Left / Alt+Right alone send `ESC b` / `ESC f` like macOS Terminal and iTerm2's "Natural
/// Text Editing": bash, zsh and fish move one word with them without any extra key setup. Other
/// combinations use xterm's modifier parameter (`ESC [1;5D` for Ctrl+Left).
fn encode_modified_navigation(key: &str, control: bool, alt: bool, shift: bool) -> Option<Vec<u8>> {
    if !(control || alt || shift) {
        return None;
    }
    let final_byte = match key {
        "up" => b'A',
        "down" => b'B',
        "right" => b'C',
        "left" => b'D',
        "home" => b'H',
        "end" => b'F',
        _ => return None,
    };
    if alt && !control && !shift {
        match final_byte {
            b'D' => return Some(b"\x1bb".to_vec()),
            b'C' => return Some(b"\x1bf".to_vec()),
            _ => {}
        }
    }
    let param = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(control);
    let mut out = b"\x1b[1;".to_vec();
    out.push(b'0' + param);
    out.push(final_byte);
    Some(out)
}

/// Maps a key pressed with `Ctrl` to its ASCII C0 control byte (`0x00..=0x1f`).
fn control_byte(key: &str) -> Option<u8> {
    if key == "space" {
        return Some(0x00);
    }
    if key.len() != 1 {
        return None;
    }
    let byte = *key.as_bytes().first()?;
    match byte.to_ascii_lowercase() {
        b' ' | b'@' => Some(0x00),
        b'a'..=b'z' => Some(byte.to_ascii_lowercase() - b'a' + 1),
        b'[' => Some(0x1b),
        b'\\' => Some(0x1c),
        b']' => Some(0x1d),
        b'^' => Some(0x1e),
        b'_' | b'/' => Some(0x1f),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
