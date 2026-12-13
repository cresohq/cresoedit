use crate::hex::{
    BYTES_PER_ROW, HexCursor, HexPane, Motion, RowLayout, moved, parse_hex_bytes, parse_offset,
    printable, row_count,
};

#[test]
fn rows_show_offset_hex_and_text_and_pad_a_partial_last_row() {
    let layout = RowLayout::for_len(20);
    let mut row = String::new();
    layout.format_row(16, &[0x41, 0x00, 0xFF, 0x7E], &mut row);
    assert_eq!(row.len(), layout.width());
    assert!(row.starts_with("00000010  41 00 FF 7E "), "{row}");
    assert!(row.ends_with("A..~            "), "{row:?}");
    layout.format_row(0, &[0x30; 16], &mut row);
    assert_eq!(
        row,
        "00000000  30 30 30 30 30 30 30 30  30 30 30 30 30 30 30 30  0000000000000000"
    );
}

#[test]
fn offsets_widen_for_large_files() {
    assert_eq!(RowLayout::for_len(0).digits(), 8);
    assert_eq!(RowLayout::for_len(0xFFFF_FFFF).digits(), 8);
    assert_eq!(RowLayout::for_len(0x1_0000_0000).digits(), 9);
}

#[test]
fn every_column_maps_to_its_byte() {
    let layout = RowLayout::for_len(16);
    for index in 0..16 {
        let col = layout.hex_col(index);
        assert_eq!(layout.hit(col), (HexPane::Hex, index, false));
        assert_eq!(layout.hit(col + 1), (HexPane::Hex, index, true));
        assert_eq!(
            layout.hit(layout.text_col(index)),
            (HexPane::Text, index, false)
        );
    }
    assert_eq!(layout.hit(0), (HexPane::Hex, 0, false));
    assert_eq!(layout.hit(layout.width() + 10), (HexPane::Text, 15, false));
    // The extra gap after the eighth byte belongs to it.
    assert_eq!(layout.hit(layout.hex_col(8) - 1).1, 7);
}

#[test]
fn row_count_includes_the_append_row() {
    assert_eq!(row_count(0), 1);
    assert_eq!(row_count(15), 1);
    assert_eq!(row_count(16), 2);
    assert_eq!(row_count(17), 2);
}

#[test]
fn printable_shows_dots_for_control_and_high_bytes() {
    assert_eq!(printable(b'a'), 'a');
    assert_eq!(printable(b' '), ' ');
    assert_eq!(printable(0x00), '.');
    assert_eq!(printable(0x7F), '.');
    assert_eq!(printable(0xE9), '.');
}

#[test]
fn offsets_parse_as_decimal_or_hex() {
    assert_eq!(parse_offset("4096"), Some(4096));
    assert_eq!(parse_offset(" 0x1F "), Some(31));
    assert_eq!(parse_offset("0X1f"), Some(31));
    assert_eq!(parse_offset("1Fh"), Some(31));
    assert_eq!(parse_offset("1_000"), Some(1000));
    assert_eq!(parse_offset(""), None);
    assert_eq!(parse_offset("0x"), None);
    assert_eq!(parse_offset("1F"), None);
    assert_eq!(parse_offset("-1"), None);
    assert_eq!(parse_offset("+1"), None);
}

#[test]
fn hex_queries_need_whole_bytes() {
    assert_eq!(
        parse_hex_bytes("DE AD be ef"),
        Some(vec![0xDE, 0xAD, 0xBE, 0xEF])
    );
    assert_eq!(
        parse_hex_bytes("deadbeef"),
        Some(vec![0xDE, 0xAD, 0xBE, 0xEF])
    );
    assert_eq!(parse_hex_bytes("0x00 0xff"), Some(vec![0x00, 0xFF]));
    assert_eq!(parse_hex_bytes("abc"), None);
    assert_eq!(parse_hex_bytes("+f"), None);
    assert_eq!(parse_hex_bytes("zz"), None);
    assert_eq!(parse_hex_bytes("   "), None);
}

#[test]
fn motions_stay_inside_the_buffer_and_reach_the_append_position() {
    let len = 40;
    assert_eq!(moved(0, Motion::Left, len), 0);
    assert_eq!(moved(39, Motion::Right, len), 40);
    assert_eq!(moved(40, Motion::Right, len), 40);
    assert_eq!(moved(5, Motion::Up, len), 5);
    assert_eq!(moved(20, Motion::Up, len), 4);
    assert_eq!(moved(30, Motion::Down, len), 30);
    assert_eq!(moved(20, Motion::Down, len), 36);
    assert_eq!(moved(20, Motion::RowStart, len), 16);
    assert_eq!(moved(20, Motion::RowEnd, len), 31);
    assert_eq!(moved(33, Motion::RowEnd, len), 40);
    assert_eq!(moved(39, Motion::PageUp(2), len), 39 - 2 * BYTES_PER_ROW);
    assert_eq!(moved(0, Motion::PageDown(10), len), 40);
    assert_eq!(moved(17, Motion::Start, len), 0);
    assert_eq!(moved(17, Motion::End, len), 40);
    assert_eq!(moved(99, Motion::Left, len), 39);
    assert_eq!(moved(0, Motion::Right, 0), 0);
}

#[test]
fn selections_include_both_ends_and_stop_at_the_end() {
    let mut cursor = HexCursor::default();
    assert_eq!(cursor.selection(10), None);
    cursor.move_to(3, false);
    cursor.move_to(6, true);
    assert_eq!(cursor.selection(10), Some(3..7));
    cursor.move_to(1, true);
    assert_eq!(cursor.selection(10), Some(1..4));
    cursor.move_to(10, true);
    assert_eq!(cursor.selection(10), Some(3..10));
    cursor.move_to(5, false);
    assert_eq!(cursor.selection(10), None);
    cursor.anchor = Some(9);
    cursor.offset = 12;
    cursor.low_nibble = true;
    cursor.clamp(4);
    assert_eq!(
        (cursor.offset, cursor.anchor, cursor.low_nibble),
        (4, Some(4), false)
    );
}
