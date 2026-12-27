//! Terminal-safe sanitization for untrusted agent text.
//!
//! Text the user decides on (titles, commands, permission details, plans) keeps every character and
//! shows control characters escaped, so nothing can be hidden. Streamed prose drops ANSI escape
//! sequences instead, because they are only formatting there.

use std::fmt::Write as _;

/// Sanitizes streamed multi-line text (assistant prose, thinking, errors).
///
/// ANSI escape sequences and carriage returns are stripped, `\n` and `\t` are preserved, and
/// other control or bidirectional override characters are rendered as `\xNN` / `\u{XXXX}`.
///
/// Never use it for text the user approves: see [`escape_multiline`].
pub(crate) fn sanitize_multiline(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\x1b' => skip_escape_sequence(&mut chars),
            '\r' => {}
            '\n' | '\t' => out.push(ch),
            _ => push_visible(ch, &mut out),
        }
    }
    out
}

/// Escapes multi-line text the user decides on (permission details, plan bodies).
///
/// Nothing is removed: `ESC` becomes `\x1b` and the text after it stays. `\n` and `\t` are
/// preserved, and `\r\n` counts as a normal line break.
pub(crate) fn escape_multiline(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' => out.push_str("\\r"),
            '\n' | '\t' => out.push(ch),
            c if is_invisible_char(c) => write_escaped_char(c, &mut out),
            _ => push_visible(ch, &mut out),
        }
    }
    out
}

/// Escapes single-line fields (titles, commands, file paths, tool names, option labels).
///
/// Nothing is removed, and `\n`, `\r`, and `\t` are escaped too, so a field can never inject
/// fake lines or mimic CLI prompts.
pub(crate) fn sanitize_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if is_invisible_char(c) => write_escaped_char(c, &mut out),
            _ => push_visible(ch, &mut out),
        }
    }
    out
}

fn push_visible(ch: char, out: &mut String) {
    if is_unsafe_char(ch) {
        write_escaped_char(ch, out);
    } else {
        out.push(ch);
    }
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

/// Characters without a visible shape. Prose keeps them because emoji and some scripts need them.
const fn is_invisible_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{e0000}'..='\u{e0fff}'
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
