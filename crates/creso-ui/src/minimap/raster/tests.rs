use std::sync::Arc;

use super::{RasterSpec, rasterize};
use crate::minimap::lines::{LineRuns, Run};

const BG: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

fn line(runs: &[(u16, u16, [u8; 4])]) -> LineRuns {
    runs.iter()
        .map(|&(start, end, color)| Run { start, end, color })
        .collect::<Vec<_>>()
        .into()
}

fn spec(width: u32, height: u32, row_height: f32) -> RasterSpec {
    RasterSpec {
        width,
        height,
        row_height,
        column_width: 1.0,
        background: BG,
    }
}

/// BGRA pixel at `(x, y)`.
fn pixel(pixels: &[u8], width: u32, x: usize, y: usize) -> Option<[u8; 4]> {
    let start = (y * usize::try_from(width).ok()? + x) * 4;
    let bytes = pixels.get(start..start + 4)?;
    <[u8; 4]>::try_from(bytes).ok()
}

#[test]
fn fills_the_background_and_blends_runs_in_bgra() {
    let lines = vec![line(&[(1, 3, RED)])];
    let pixels = rasterize(&lines, &spec(4, 2, 2.0));
    assert_eq!(pixels.len(), 4 * 2 * 4);
    assert_eq!(pixel(&pixels, 4, 0, 0), Some([0, 0, 0, 255]));
    // Red at 75 % over black, stored as B, G, R, A.
    assert_eq!(pixel(&pixels, 4, 1, 0), Some([0, 0, 191, 255]));
    assert_eq!(pixel(&pixels, 4, 2, 1), Some([0, 0, 191, 255]));
    assert_eq!(pixel(&pixels, 4, 3, 0), Some([0, 0, 0, 255]));
}

#[test]
fn tall_rows_leave_a_gap_between_lines() {
    let lines = vec![line(&[(0, 1, WHITE)]), line(&[(0, 1, WHITE)])];
    let pixels = rasterize(&lines, &spec(1, 8, 4.0));
    let lit: Vec<bool> = (0..8)
        .map(|y| pixel(&pixels, 1, 0, y).is_some_and(|p| p != [0, 0, 0, 255]))
        .collect();
    assert_eq!(lit, vec![true, true, true, false, true, true, true, false]);
}

#[test]
fn dense_rows_show_the_first_line_with_text() {
    // Four lines per pixel row; only the third line of the first row has text.
    let empty: LineRuns = Arc::from([]);
    let lines = vec![
        empty.clone(),
        empty.clone(),
        line(&[(0, 2, WHITE)]),
        empty.clone(),
        empty.clone(),
        empty.clone(),
        empty.clone(),
        empty,
    ];
    let pixels = rasterize(&lines, &spec(2, 2, 0.25));
    assert!(pixel(&pixels, 2, 1, 0).is_some_and(|p| p != [0, 0, 0, 255]));
    assert_eq!(pixel(&pixels, 2, 1, 1), Some([0, 0, 0, 255]));
}

#[test]
fn runs_past_the_right_edge_are_clipped() {
    let lines = vec![line(&[(2, 200, WHITE)])];
    let pixels = rasterize(&lines, &spec(3, 1, 1.0));
    assert_eq!(pixels.len(), 12);
    assert!(pixel(&pixels, 3, 2, 0).is_some_and(|p| p != [0, 0, 0, 255]));
}
