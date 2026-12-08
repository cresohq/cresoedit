//! Single-byte code pages: Windows-1252, ISO-8859-1 (Latin-1), and ISO-8859-15 (Latin-9).
//!
//! Every byte decodes to exactly one character and every character decodes from at most one
//! byte, so decoding and encoding unchanged text gives back the original bytes.

/// A code page that maps each byte to one character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SingleByte {
    /// Windows-1252 as browsers decode it: the five unassigned bytes map to C1 controls.
    Windows1252,
    /// ISO-8859-1: byte value equals code point.
    Latin1,
    /// ISO-8859-15: ISO-8859-1 with eight positions replaced (euro sign and others).
    Latin9,
}

/// Characters for the bytes `0x80..=0x9F` in Windows-1252.
///
/// The unassigned bytes `0x81`, `0x8D`, `0x8F`, `0x90`, and `0x9D` decode to the C1 control of the
/// same value, so they survive a round trip.
const WINDOWS_1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// The positions where ISO-8859-15 differs from ISO-8859-1.
const LATIN9_CHANGES: [(u8, char); 8] = [
    (0xA4, '\u{20AC}'),
    (0xA6, '\u{0160}'),
    (0xA8, '\u{0161}'),
    (0xB4, '\u{017D}'),
    (0xB8, '\u{017E}'),
    (0xBC, '\u{0152}'),
    (0xBD, '\u{0153}'),
    (0xBE, '\u{0178}'),
];

impl SingleByte {
    /// The character `byte` stands for.
    pub(super) fn decode_byte(self, byte: u8) -> char {
        match self {
            Self::Latin1 => char::from(byte),
            Self::Windows1252 => byte
                .checked_sub(0x80)
                .and_then(|index| WINDOWS_1252_HIGH.get(usize::from(index)))
                .copied()
                .unwrap_or_else(|| char::from(byte)),
            Self::Latin9 => LATIN9_CHANGES
                .iter()
                .find_map(|&(from, ch)| (from == byte).then_some(ch))
                .unwrap_or_else(|| char::from(byte)),
        }
    }

    /// The byte for `ch`, or `None` when this code page has no such character.
    pub(super) fn encode_char(self, ch: char) -> Option<u8> {
        if ch.is_ascii() {
            return u8::try_from(ch).ok();
        }
        match self {
            Self::Latin1 => u8::try_from(ch).ok(),
            Self::Windows1252 => match u8::try_from(ch) {
                Ok(byte) if byte >= 0xA0 => Some(byte),
                _ => WINDOWS_1252_HIGH
                    .iter()
                    .position(|&high| high == ch)
                    .and_then(|index| u8::try_from(index).ok())
                    .map(|index| 0x80 + index),
            },
            Self::Latin9 => LATIN9_CHANGES
                .iter()
                .find_map(|&(byte, changed)| (changed == ch).then_some(byte))
                .or_else(|| {
                    u8::try_from(ch)
                        .ok()
                        .filter(|byte| LATIN9_CHANGES.iter().all(|&(from, _)| from != *byte))
                }),
        }
    }

    /// Decodes all of `bytes`; never fails.
    pub(super) fn decode(self, bytes: &[u8]) -> String {
        let mut text = String::with_capacity(bytes.len().saturating_add(bytes.len() / 2));
        text.extend(bytes.iter().map(|&byte| self.decode_byte(byte)));
        text
    }
}
