//! Row text and column geometry of the hex view, plus parsing of offsets and byte queries.
//!
//! A row is one monospace line: the offset, 16 bytes in hex (an extra space after the eighth),
//! and the same bytes as printable characters. Every byte maps to fixed columns, so a click
//! position turns into a byte by arithmetic alone.

use std::fmt::Write as _;

/// Bytes shown per row.
pub const BYTES_PER_ROW: u64 = 16;

const ROW: usize = 16;
/// Spaces between the offset and the first hex byte.
const OFFSET_GAP: usize = 2;
/// Width of the hex area: three columns per byte plus the extra space in the middle.
const HEX_WIDTH: usize = ROW * 3 + 1;
/// Spaces between the hex area's trailing space and the characters.
const TEXT_GAP: usize = 1;

/// Which column of the view has the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HexPane {
    /// The hexadecimal bytes: typing hex digits edits nibbles.
    #[default]
    Hex,
    /// The printable characters: typing writes the characters' bytes.
    Text,
}

/// Rows needed for `len` bytes, including the row of the append position after the last byte
/// (so an empty buffer has one row).
pub const fn row_count(len: u64) -> u64 {
    len / BYTES_PER_ROW + 1
}

/// The character shown for `byte` in the text column (`.` for anything not printable ASCII).
pub const fn printable(byte: u8) -> char {
    if byte >= 0x20 && byte < 0x7F {
        byte as char
    } else {
        '.'
    }
}

/// Column positions of a row for a buffer whose offsets need `digits` hex digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowLayout {
    digits: usize,
}

impl RowLayout {
    /// The layout for a buffer of `len` bytes: at least eight offset digits.
    pub fn for_len(len: u64) -> Self {
        let bits = len.bit_width();
        let digits = usize::try_from(bits.div_ceil(4)).unwrap_or(16).max(8);
        Self { digits }
    }

    /// Digits of the offset column.
    pub const fn digits(&self) -> usize {
        self.digits
    }

    /// First column of byte `index`'s two hex digits.
    pub const fn hex_col(&self, index: usize) -> usize {
        self.digits + OFFSET_GAP + index * 3 + if index >= ROW / 2 { 1 } else { 0 }
    }

    /// Column of byte `index`'s character.
    pub const fn text_col(&self, index: usize) -> usize {
        self.digits + OFFSET_GAP + HEX_WIDTH + TEXT_GAP + index
    }

    /// Characters per row.
    pub const fn width(&self) -> usize {
        self.text_col(ROW)
    }

    /// The byte under column `col`: its pane, index in the row, and whether the column is the
    /// second hex digit. Columns left of the bytes map to the first byte, right of them to the
    /// last.
    pub fn hit(&self, col: usize) -> (HexPane, usize, bool) {
        let text_start = self.text_col(0);
        if col >= text_start - TEXT_GAP {
            let index = col.saturating_sub(text_start).min(ROW - 1);
            return (HexPane::Text, index, false);
        }
        for index in (0..ROW).rev() {
            let start = self.hex_col(index);
            if col >= start {
                return (HexPane::Hex, index, col == start + 1);
            }
        }
        (HexPane::Hex, 0, false)
    }

    /// Writes the row for `bytes` (at most 16) at `offset` into `out`, padded to the full
    /// width so the text column stays aligned on a short last row.
    pub fn format_row(&self, offset: u64, bytes: &[u8], out: &mut String) {
        out.clear();
        let _ = write!(out, "{offset:0width$X}", width = self.digits);
        out.push_str("  ");
        for index in 0..ROW {
            if index == ROW / 2 {
                out.push(' ');
            }
            match bytes.get(index) {
                Some(&byte) => {
                    out.push(hex_digit(byte >> 4));
                    out.push(hex_digit(byte & 0x0F));
                }
                None => out.push_str("  "),
            }
            out.push(' ');
        }
        out.push(' ');
        for index in 0..ROW {
            out.push(bytes.get(index).map_or(' ', |&byte| printable(byte)));
        }
    }
}

/// Parses an offset typed by the user: decimal (`4096`), or hexadecimal with a `0x` prefix or
/// an `h` suffix (`0x1000`, `1000h`). Underscores and surrounding spaces are ignored.
pub fn parse_offset(text: &str) -> Option<u64> {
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
pub fn parse_hex_bytes(text: &str) -> Option<Vec<u8>> {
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

/// The uppercase hex digit for a value below 16.
const fn hex_digit(value: u8) -> char {
    match value {
        0..=9 => (b'0' + value) as char,
        10..=15 => (b'A' + value - 10) as char,
        _ => '?',
    }
}
