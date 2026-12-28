use creso_kit::component::input::Rope;
use creso_kit::{Bounds, Hsla, hsla, point, px, size};

use super::{
    byte_channels, swatch_before_anchor, swatch_from_geometry, swatch_in_cell, swatch_slot_byte,
    swatch_visual_start,
};

fn hash_offset(text: &Rope) -> Option<usize> {
    text.bytes()
        .enumerate()
        .find_map(|(ix, byte)| (byte == b'#').then_some(ix))
}

#[test]
fn picker_channels_round_and_saturate_alpha() {
    let color = hsla(0.0, 1.0, 0.5, 0.5);
    assert_eq!(byte_channels(color), [255, 0, 0, 128]);
    for (alpha, expected) in [(-1.0, 0), (2.0, 255), (f32::NAN, 0)] {
        assert_eq!(
            byte_channels(Hsla { a: alpha, ..color }),
            [255, 0, 0, expected]
        );
    }
}

#[test]
fn fallback_overlay_stays_inside_the_viewport() {
    let viewport = Bounds::new(point(px(100.), px(200.)), size(px(300.), px(100.)));
    let anchor = |x, y| Bounds::new(point(px(x), px(y)), size(px(0.), px(20.)));
    // 150 - side(10) - gap(2) = 138
    let swatch = swatch_before_anchor(viewport, anchor(150., 220.), px(20.), px(10.));
    assert_eq!(
        swatch,
        Some(Bounds::new(
            point(px(138.), px(225.)),
            size(px(10.), px(10.))
        ))
    );
    assert!(swatch_before_anchor(viewport, anchor(108., 220.), px(20.), px(10.)).is_none());
    assert!(swatch_before_anchor(viewport, anchor(150., 192.), px(20.), px(10.)).is_none());
    assert!(swatch_before_anchor(viewport, anchor(150., 292.), px(20.), px(10.)).is_none());
}

#[test]
fn prefers_whitespace_slot_before_quoted_or_bare_colors() -> Result<(), &'static str> {
    let quoted = Rope::from(r##"color: "#8494ad""##);
    let hash = hash_offset(&quoted).ok_or("quoted hash")?;
    assert_eq!(swatch_visual_start(&quoted, hash), hash - 1);
    assert_eq!(swatch_slot_byte(&quoted, hash), Some(hash - 2));
    assert_eq!(quoted.get_byte(hash - 2), Some(b' '));

    let bare = Rope::from("color: #8494ad;");
    let bare_hash = hash_offset(&bare).ok_or("bare hash")?;
    assert_eq!(swatch_visual_start(&bare, bare_hash), bare_hash);
    assert_eq!(swatch_slot_byte(&bare, bare_hash), Some(bare_hash - 1));

    let tight = Rope::from(r##"x:"#fff""##);
    let tight_hash = hash_offset(&tight).ok_or("tight hash")?;
    assert_eq!(swatch_visual_start(&tight, tight_hash), tight_hash - 1);
    assert_eq!(swatch_slot_byte(&tight, tight_hash), None);
    Ok(())
}

#[test]
fn cell_swatch_is_right_aligned_and_larger() {
    let viewport = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(200.)));
    let cell = Bounds::new(point(px(100.), px(40.)), size(px(10.), px(20.)));
    // side = 20 * 0.75 = 15; x = 100 + 10 - 15 - 2 = 93; y = 40 + 2.5
    assert_eq!(
        swatch_in_cell(viewport, cell),
        Some(Bounds::new(
            point(px(93.), px(42.5)),
            size(px(15.), px(15.))
        ))
    );
}

#[test]
fn wrapped_slot_cell_falls_back_to_a_line_sized_square_at_the_literal() {
    let viewport = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(200.)));
    // Literal starts the second visual row at the left text edge.
    let anchor = Bounds::new(point(px(20.), px(60.)), size(px(0.), px(20.)));
    // 20 - 15 - 2 = 3; 60 + (20 - 15) / 2 = 62.5
    let expected = Some(Bounds::new(point(px(3.), px(62.5)), size(px(15.), px(15.))));
    // Space at the end of row one, end of the range at the start of row two.
    let wrapped = Bounds::new(point(px(380.), px(40.)), size(px(-360.), px(40.)));
    assert_eq!(
        swatch_from_geometry(viewport, anchor, Some(wrapped)),
        expected
    );
    // Taller than one line even with a positive width.
    let tall = Bounds::new(point(px(10.), px(40.)), size(px(10.), px(40.)));
    assert_eq!(swatch_from_geometry(viewport, anchor, Some(tall)), expected);
    assert_eq!(swatch_from_geometry(viewport, anchor, None), expected);
}

#[test]
fn single_row_slot_cell_keeps_the_cell_swatch() {
    let viewport = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(200.)));
    let anchor = Bounds::new(point(px(110.), px(40.)), size(px(0.), px(20.)));
    let cell = Bounds::new(point(px(100.), px(40.)), size(px(10.), px(20.)));
    assert_eq!(
        swatch_from_geometry(viewport, anchor, Some(cell)),
        swatch_in_cell(viewport, cell)
    );
}
