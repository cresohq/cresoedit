//! Row text and column geometry of the hex view, plus parsing of offsets and byte queries.
//!
//! A row is one monospace line: the offset, 16 bytes in hex (an extra space after the eighth),
//! and the same bytes as printable characters. Every byte maps to fixed columns, so a click
//! position turns into a byte by arithmetic alone.

/// Bytes shown per row.
pub(crate) const BYTES_PER_ROW: u64 = 16;

/// Which column of the view has the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HexPane {
    /// The hexadecimal bytes: typing hex digits edits nibbles.
    #[default]
    Hex,
    /// The printable characters: typing writes the characters' bytes.
    Text,
}

/// Rows needed for `len` bytes, including the row of the append position after the last byte
/// (so an empty buffer has one row).
pub(crate) const fn row_count(len: u64) -> u64 {
    len / BYTES_PER_ROW + 1
}

/// The character shown for `byte` in the text column (`.` for anything not printable ASCII).
pub(crate) const fn printable(byte: u8) -> char {
    if byte >= 0x20 && byte < 0x7F {
        byte as char
    } else {
        '.'
    }
}

/// Hex digits of the offset column for a buffer of `len` bytes: at least eight.
pub(crate) fn offset_digits(len: u64) -> usize {
    usize::try_from(len.bit_width().div_ceil(4))
        .unwrap_or(16)
        .max(8)
}

/// Parses an offset typed by the user: decimal (`4096`), or hexadecimal with a `0x` prefix or
/// an `h` suffix (`0x1000`, `1000h`). Underscores and surrounding spaces are ignored.
pub(crate) fn parse_offset(text: &str) -> Option<u64> {
    let text: String = text.trim().chars().filter(|ch| *ch != '_').collect();
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_suffix('h'))
        .or_else(|| text.strip_suffix('H'));
    match hex {
        Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()) => {
            u64::from_str_radix(digits, 16).ok()
        }
        None if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => text.parse().ok(),
        _ => None,
    }
}

/// Parses a hex byte query such as `DE AD be ef`, `deadbeef`, or `0xDE 0xAD`. Every byte needs
/// two digits; `None` for anything else or an empty query.
pub(crate) fn parse_hex_bytes(text: &str) -> Option<Vec<u8>> {
    let mut digits = String::new();
    for token in text.split_whitespace() {
        let token = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token);
        digits.push_str(token);
    }
    if digits.is_empty() || !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [high, low] => Some(hex_value(*high)? << 4 | hex_value(*low)?),
            _ => None,
        })
        .collect()
}

/// The value of one hex digit.
const fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}
