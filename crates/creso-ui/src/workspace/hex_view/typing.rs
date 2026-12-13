//! What a typed character does in the hex view, decided without GPUI.

use creso_core::hex::HexPane;

/// A typed character in one of the panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Typed {
    /// A hex digit in the hex pane (its value, 0 to 15).
    Nibble(u8),
    /// A character in the text pane, as its UTF-8 bytes.
    Bytes(Vec<u8>),
}

/// The input a key produced in `pane`, or `None` when it does not edit (control characters,
/// non-hex characters in the hex pane).
pub(super) fn typed(pane: HexPane, key_char: &str) -> Option<Typed> {
    if key_char.is_empty() || key_char.chars().any(char::is_control) {
        return None;
    }
    match pane {
        HexPane::Hex => {
            let mut chars = key_char.chars();
            let digit = chars.next()?.to_digit(16)?;
            if chars.next().is_some() {
                return None;
            }
            u8::try_from(digit).ok().map(Typed::Nibble)
        }
        HexPane::Text => Some(Typed::Bytes(key_char.as_bytes().to_vec())),
    }
}

/// The edit a hex digit makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NibbleEdit {
    /// Overwrite the byte under the cursor with this value (first digit, low half kept).
    Overwrite(u8),
    /// Insert a byte with this value (first digit in insert mode, or at the end).
    Insert(u8),
    /// Set the byte the first digit wrote to this value (second digit).
    Amend(u8),
    /// The byte under the cursor is not loaded yet.
    NeedByte,
}

/// The edit for hex digit `value` at `offset` of a buffer of `len` bytes. `current` is the
/// byte under the cursor, if loaded.
pub(super) const fn plan_nibble(
    value: u8,
    offset: u64,
    len: u64,
    low_nibble: bool,
    insert_mode: bool,
    current: Option<u8>,
) -> NibbleEdit {
    let value = value & 0x0F;
    if low_nibble && offset < len {
        return match current {
            Some(byte) => NibbleEdit::Amend((byte & 0xF0) | value),
            None => NibbleEdit::NeedByte,
        };
    }
    if insert_mode || offset >= len {
        return NibbleEdit::Insert(value << 4);
    }
    match current {
        Some(byte) => NibbleEdit::Overwrite((value << 4) | (byte & 0x0F)),
        None => NibbleEdit::NeedByte,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_digits_edit_the_hex_pane_and_characters_the_text_pane() {
        assert_eq!(typed(HexPane::Hex, "a"), Some(Typed::Nibble(10)));
        assert_eq!(typed(HexPane::Hex, "F"), Some(Typed::Nibble(15)));
        assert_eq!(typed(HexPane::Hex, "g"), None);
        assert_eq!(typed(HexPane::Hex, "ab"), None);
        assert_eq!(typed(HexPane::Text, "g"), Some(Typed::Bytes(b"g".to_vec())));
        assert_eq!(
            typed(HexPane::Text, "é"),
            Some(Typed::Bytes("é".as_bytes().to_vec()))
        );
        assert_eq!(typed(HexPane::Text, "\t"), None);
        assert_eq!(typed(HexPane::Text, ""), None);
    }

    #[test]
    fn two_digits_make_one_byte_and_keep_the_other_half() {
        assert_eq!(
            plan_nibble(0xA, 0, 4, false, false, Some(0x37)),
            NibbleEdit::Overwrite(0xA7)
        );
        assert_eq!(
            plan_nibble(0xB, 0, 4, true, false, Some(0xA7)),
            NibbleEdit::Amend(0xAB)
        );
        assert_eq!(
            plan_nibble(0xC, 1, 4, false, true, Some(0x37)),
            NibbleEdit::Insert(0xC0)
        );
        assert_eq!(
            plan_nibble(0xD, 4, 4, false, false, None),
            NibbleEdit::Insert(0xD0)
        );
        assert_eq!(
            plan_nibble(0xE, 2, 4, false, false, None),
            NibbleEdit::NeedByte
        );
        assert_eq!(
            plan_nibble(0xE, 2, 4, true, false, None),
            NibbleEdit::NeedByte
        );
    }
}
