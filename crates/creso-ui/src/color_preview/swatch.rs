//! Pure geometry, offset lookup, and channel helpers for editor color preview swatches.

use creso_kit::component::input::{EditorState, Rope};
use creso_kit::{Bounds, Hsla, Pixels, Rgba, point, px, size};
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

/// Whether a whitespace slot cell lies on one visual row.
///
/// When soft wrap breaks at the slot, `range_to_bounds` spans from the end of
/// one visual row to the start of the next: the cell is taller than a line and
/// its end sits left of its start. Such a cell is no usable chip slot.
fn is_single_row_cell(cell: Bounds<Pixels>, line_height: Pixels) -> bool {
    cell.size.width > px(0.0) && cell.size.height <= line_height + px(0.5)
}

/// Chooses the swatch from the literal's anchor and its optional slot cell.
fn swatch_from_geometry(
    viewport: Bounds<Pixels>,
    anchor: Bounds<Pixels>,
    slot_cell: Option<Bounds<Pixels>>,
) -> Option<Bounds<Pixels>> {
    let line_height = anchor.size.height;
    if let Some(cell) = slot_cell.filter(|cell| is_single_row_cell(*cell, line_height)) {
        return swatch_in_cell(viewport, cell);
    }
    swatch_before_anchor(
        viewport,
        anchor,
        line_height,
        line_height * SWATCH_LINE_RATIO,
    )
}

pub(super) fn place_swatch(
    editor: &EditorState,
    text: &Rope,
    viewport: Bounds<Pixels>,
    color_start: usize,
) -> Option<Bounds<Pixels>> {
    let start = swatch_visual_start(text, color_start);
    let anchor = editor.range_to_bounds(&(start..start))?;
    let slot_cell = swatch_slot_byte(text, color_start)
        .and_then(|slot| editor.range_to_bounds(&(slot..slot + 1)));
    swatch_from_geometry(viewport, anchor, slot_cell)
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
mod tests;
