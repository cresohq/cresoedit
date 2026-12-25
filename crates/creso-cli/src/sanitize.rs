//! Terminal-safe sanitization for untrusted agent text.
//!
//! Strips ANSI escape sequences and escapes control/bidirectional formatting characters so agent
//! output cannot hide or spoof commands inside permission prompts or plan reviews.

use std::fmt::Write as _;

/// Sanitizes multi-line text (assistant prose, thinking, plan bodies, permission details).
///
/// ANSI escape sequences and carriage returns are stripped, `\n` and `\t` are preserved, and
/// other control or bidirectional override characters are rendered as `\xNN` / `\u{XXXX}`.
pub(crate) fn sanitize_multiline(input: &str) -> String {
    sanitize(input, false)
}

/// Sanitizes single-line fields (titles, commands, file paths, tool names, option labels).
///
/// Same as [`sanitize_multiline`], except `\n`, `\r`, and `\t` are also escaped so a field can
/// never inject fake lines or mimic CLI prompts.
pub(crate) fn sanitize_line(input: &str) -> String {
    sanitize(input, true)
}

fn sanitize(input: &str, single_line: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            skip_escape_sequence(&mut chars);
            continue;
        }
        match ch {
            '\n' if single_line => out.push_str("\\n"),
            '\r' if single_line => out.push_str("\\r"),
            '\t' if single_line => out.push_str("\\t"),
            '\n' | '\t' => out.push(ch),
            '\r' => {}
            c if is_unsafe_char(c) => write_escaped_char(c, &mut out),
            c => out.push(c),
        }
    }

    out
}

/// Skips an ANSI/VT escape sequence after the leading `ESC` (`\x1b`) has been consumed.
fn skip_escape_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    let Some(next) = chars.next() else {
        return;
    };
    match next {
        // CSI: ESC [ <parameter/intermediate bytes> <final byte 0x40..=0x7e>
        '[' => {
            for ch in chars.by_ref() {
                if matches!(ch, '@'..='~') {
                    break;
                }
            }
        }
        // OSC / DCS / APC / PM / SOS: terminated by BEL (\x07) or ST (ESC \).
        ']' | 'P' | '_' | '^' | 'X' => {
            while let Some(ch) = chars.next() {
                if ch == '\x07' {
                    break;
                }
                if ch == '\x1b' && chars.peek() == Some(&'\\') {
                    chars.next();
                    break;
                }
            }
        }
        // Standard 2-byte escape sequence (e.g. ESC c, ESC 7, ESC =).
        _ => {}
    }
}

const fn is_unsafe_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}'
        )
}

fn write_escaped_char(ch: char, out: &mut String) {
    let code = ch as u32;
    if code <= 0xff {
        let _ = write!(out, "\\x{code:02x}");
    } else {
        let _ = write!(out, "\\u{{{code:x}}}");
    }
}

#[cfg(test)]
mod tests;
