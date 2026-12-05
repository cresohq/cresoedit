//! Draws the minimap picture into an opaque BGRA pixel buffer (the format GPUI images use).
//!
//! Runs off the UI thread; the result is uploaded once and painted as one image per frame.

use super::lines::{LineRuns, Rgba8};

/// Share of a run's color over the background, so the overview stays quieter than the text.
const TEXT_OPACITY: f32 = 0.75;

/// Pixel size and scale of a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RasterSpec {
    /// Width in device pixels.
    pub(crate) width: u32,
    /// Height in device pixels.
    pub(crate) height: u32,
    /// Height of one line in device pixels (may be below 1 for long files).
    pub(crate) row_height: f32,
    /// Width of one column in device pixels.
    pub(crate) column_width: f32,
    pub(crate) background: Rgba8,
}

/// Rasterizes `lines` into `spec.width * spec.height` BGRA pixels.
pub(crate) fn rasterize(lines: &[LineRuns], spec: &RasterSpec) -> Vec<u8> {
    let width = to_usize(spec.width);
    let height = to_usize(spec.height);
    let [r, g, b, _] = spec.background;
    let mut pixels: Vec<u8> = std::iter::repeat_n([b, g, r, 255], width * height)
        .flatten()
        .collect();
    if spec.row_height <= 0.0 || spec.column_width <= 0.0 || lines.is_empty() {
        return pixels;
    }
    // Leave a one-pixel gap between rows once they are tall enough to tell lines apart.
    let gap = if spec.row_height >= 3.0 { 1.0 } else { 0.0 };
    for (py, row) in pixels.chunks_exact_mut(width * 4).enumerate() {
        if let Some(line) = line_for_pixel_row(lines, py, spec.row_height, gap) {
            paint_line(row, line, spec);
        }
    }
    pixels
}

/// The line drawn in pixel row `py`, or `None` for gaps and rows past the end.
fn line_for_pixel_row(
    lines: &[LineRuns],
    py: usize,
    row_height: f32,
    gap: f32,
) -> Option<&LineRuns> {
    let top = to_f32(py);
    if row_height >= 1.0 {
        let line = (top / row_height).floor();
        let inside = line.mul_add(-row_height, top);
        if inside >= row_height - gap {
            return None;
        }
        return lines.get(to_index(line));
    }
    // Several lines share this pixel row: show the first one with text.
    let first = to_index((top / row_height).floor());
    let last = to_index(((top + 1.0) / row_height).ceil()).max(first + 1);
    lines
        .get(first..last.min(lines.len()))?
        .iter()
        .find(|line| !line.is_empty())
}

fn paint_line(row: &mut [u8], line: &LineRuns, spec: &RasterSpec) {
    let width = to_usize(spec.width);
    for run in line.iter() {
        let start = to_index((f32::from(run.start) * spec.column_width).round());
        let end = to_index((f32::from(run.end) * spec.column_width).round())
            .max(start + 1)
            .min(width);
        if start >= end {
            continue;
        }
        let [b, g, r, a] = blend(run.color, spec.background);
        if let Some(pixels) = row.get_mut(start * 4..end * 4) {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&[b, g, r, a]);
            }
        }
    }
}

/// `color` over the opaque `background`, as BGRA.
fn blend(color: Rgba8, background: Rgba8) -> [u8; 4] {
    let alpha = f32::from(color[3]) / 255.0 * TEXT_OPACITY;
    let mix = |fg: u8, bg: u8| {
        let value = (f32::from(fg) - f32::from(bg)).mul_add(alpha, f32::from(bg));
        num_traits::ToPrimitive::to_u8(&value.round().clamp(0.0, 255.0)).unwrap_or(bg)
    };
    [
        mix(color[2], background[2]),
        mix(color[1], background[1]),
        mix(color[0], background[0]),
        255,
    ]
}

fn to_usize(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

fn to_f32(value: usize) -> f32 {
    num_traits::ToPrimitive::to_f32(&value).unwrap_or(f32::MAX)
}

fn to_index(value: f32) -> usize {
    num_traits::ToPrimitive::to_usize(&value.max(0.0)).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
