//! Pure geometry, offset lookup, and channel helpers for editor color preview swatches.

use creso_extensions::color_api::ColorMatch;
use gpui_kit::component::input::{EditorState, Rope};
use gpui_kit::{Bounds, Hsla, Pixels, Rgba, point, px, size};
use num_traits::ToPrimitive as _;

/// Gap between chip and the following quote / `#`.
const SWATCH_GAP: f32 = 2.0;
/// Swatch side as a fraction of line height (also used inside whitespace cells).
const SWATCH_LINE_RATIO: f32 = 0.75;

/// Visual start of the color: opening quote when present, otherwise `#` / `rgb`.
fn swatch_visual_start(text: &Rope, color_start: usize) -> usize {
    let Some(prev) = color_start.checked_sub(1) else {
        return color_start;
    };
    match text.get_byte(prev) {
        Some(b'"' | b'\'') => prev,
        _ => color_start,
    }
}

/// Whitespace byte immediately before the visual start, if any.
///
/// That character cell is the reserved chip slot (`: "#rrggbb"` → the space).
fn swatch_slot_byte(text: &Rope, color_start: usize) -> Option<usize> {
    let visual = swatch_visual_start(text, color_start);
    let prev = visual.checked_sub(1)?;
    match text.get_byte(prev) {
        Some(b) if b == b' ' || b == b'\t' => Some(prev),
        _ => None,
    }
}

fn swatch_in_viewport(viewport: Bounds<Pixels>, swatch: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    (viewport.contains(&swatch.origin) && viewport.contains(&swatch.bottom_right()))
        .then_some(swatch)
}

/// Square right-aligned in the whitespace cell, flush toward the quote.
///
/// Left of the chip the cell stays empty, so `: "#…"` still reads with a gap;
/// the chip sits larger (line-height based) against the string.
fn swatch_in_cell(viewport: Bounds<Pixels>, cell: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let side = (cell.size.height * SWATCH_LINE_RATIO).max(px(1.0));
    let origin = cell.origin
        + point(
            cell.size.width - side - px(SWATCH_GAP),
            (cell.size.height - side) * 0.5,
        );
    swatch_in_viewport(viewport, Bounds::new(origin, size(side, side)))
}

/// Fallback when no whitespace slot exists: overlay just left of the visual start.
fn swatch_before_anchor(
    viewport: Bounds<Pixels>,
    anchor: Bounds<Pixels>,
    line_height: Pixels,
    side: Pixels,
) -> Option<Bounds<Pixels>> {
    let origin = anchor.origin + point(-side - px(SWATCH_GAP), (line_height - side) * 0.5);
    swatch_in_viewport(viewport, Bounds::new(origin, size(side, side)))
}

pub(super) fn place_swatch(
    editor: &EditorState,
    text: &Rope,
    viewport: Bounds<Pixels>,
    color_start: usize,
) -> Option<Bounds<Pixels>> {
    if let Some(slot) = swatch_slot_byte(text, color_start) {
        let cell = editor.range_to_bounds(&(slot..slot + 1))?;
        return swatch_in_cell(viewport, cell);
    }
    let start = swatch_visual_start(text, color_start);
    let anchor = editor.range_to_bounds(&(start..start))?;
    let line_height = anchor.size.height;
    swatch_before_anchor(
        viewport,
        anchor,
        line_height,
        line_height * SWATCH_LINE_RATIO,
    )
}

pub(super) fn color_at_offset(literals: &[ColorMatch], offset: usize) -> Option<&ColorMatch> {
    let index = literals.partition_point(|literal| literal.range.end <= offset);
    literals
        .get(index)
        .filter(|literal| literal.range.contains(&offset))
}

pub(super) fn byte_channels(color: Hsla) -> [u8; 4] {
    let rgba = Rgba::from(color);
    [rgba.r, rgba.g, rgba.b, rgba.a].map(|channel| {
        (channel.clamp(0.0, 1.0) * 255.0)
            .round()
            .to_u8()
            .unwrap_or(0)
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Rope;
    use gpui_kit::{Bounds, Hsla, hsla, point, px, size};

    use super::{
        ColorMatch, byte_channels, color_at_offset, swatch_before_anchor, swatch_in_cell,
        swatch_slot_byte, swatch_visual_start,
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
    fn finds_color_with_half_open_utf8_offsets() {
        let colors = [
            ColorMatch {
                range: 3..7,
                rgba: [255, 0, 0, 255],
            },
            ColorMatch {
                range: 8..12,
                rgba: [0, 255, 0, 255],
            },
        ];
        assert!(color_at_offset(&colors, 2).is_none());
        assert_eq!(color_at_offset(&colors, 6), colors.first());
        assert!(color_at_offset(&colors, 7).is_none());
        assert_eq!(color_at_offset(&colors, 8), colors.last());
        assert!(color_at_offset(&colors, 12).is_none());
    }
}
