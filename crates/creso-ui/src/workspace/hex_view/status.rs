//! The position text in the hex tab's toolbar.

use creso_core::FileKind;
use creso_core::hex::HexCursor;

/// `Offset 0x1F (31) · 4 bytes selected · 1.2 KB`, with the selection part only when bytes are
/// selected.
pub(super) fn status_text(cursor: &HexCursor, len: u64) -> String {
    let offset = cursor.offset;
    let mut text = cursor.selection(len).map_or_else(
        || format!("Offset 0x{offset:X} ({offset})"),
        |range| {
            let count = range.end - range.start;
            let unit = if count == 1 { "byte" } else { "bytes" };
            format!(
                "0x{:X}–0x{:X} · {count} {unit} selected",
                range.start,
                range.end - 1
            )
        },
    );
    text.push_str(" · ");
    text.push_str(&FileKind::format_byte_size(len));
    text
}

#[cfg(test)]
mod tests {
    use creso_core::hex::HexCursor;

    use super::status_text;

    #[test]
    fn shows_the_offset_or_the_selection_and_the_size() {
        let mut cursor = HexCursor::default();
        cursor.move_to(31, false);
        assert_eq!(status_text(&cursor, 2048), "Offset 0x1F (31) · 2.0 KB");
        cursor.move_to(34, true);
        assert_eq!(
            status_text(&cursor, 2048),
            "0x1F–0x22 · 4 bytes selected · 2.0 KB"
        );
        cursor.move_to(0, false);
        cursor.move_to(0, true);
        assert_eq!(status_text(&cursor, 10), "0x0–0x0 · 1 byte selected · 10 B");
    }
}
