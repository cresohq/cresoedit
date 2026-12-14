//! Channel order of rendered pixels: tiles are RGBA.

use std::fmt::Write as _;
use std::path::Path;

use super::{PdfiumEngine, TestResult, clip};
use crate::model::Rotation;
use crate::pdf::Engine;

/// Fill operators of the four 50 pt wide patches, left to right, with their expected RGBA.
const PATCHES: [(&str, [u8; 4]); 4] = [
    // Orange RGB 255, 165, 0 (165 / 255 = 0.647058…).
    ("1 0.64706 0 rg", [255, 165, 0, 255]),
    ("1 0 0 rg", [255, 0, 0, 255]),
    ("0 0 1 rg", [0, 0, 255, 255]),
    // Neutral control: RGB 51, 51, 51 reads the same in either order.
    ("0.2002 g", [51, 51, 51, 255]),
];

/// A one-page 200 × 100 pt PDF with the patches side by side.
fn colors_pdf() -> Result<Vec<u8>, std::fmt::Error> {
    let mut content = String::new();
    for ((fill, _), index) in PATCHES.iter().zip(0_u32..) {
        write!(content, "{fill} {} 0 50 100 re f ", index * 50)?;
    }
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (number, object) in (1_u32..).zip(&objects) {
        offsets.push(pdf.len());
        write!(pdf, "{number} 0 obj\n{object}\nendobj\n")?;
    }
    let xref = pdf.len();
    let count = objects.len() + 1;
    write!(pdf, "xref\n0 {count}\n0000000000 65535 f \n")?;
    for offset in offsets {
        writeln!(pdf, "{offset:010} 00000 n ")?;
    }
    write!(
        pdf,
        "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    )?;
    Ok(pdf.into_bytes())
}

/// The RGBA pixel at (`x`, `y`) of a `width` pixels wide render.
fn pixel(pixels: &[u8], width: usize, x: usize, y: usize) -> Option<[u8; 4]> {
    let start = (y * width + x) * 4;
    pixels.get(start..start + 4)?.try_into().ok()
}

pub(super) fn renders_rgba_channels_in_order(engine: PdfiumEngine, _fixture: &Path) -> TestResult {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("colors.pdf");
    std::fs::write(&source, colors_pdf()?)?;
    let document = engine.open(&source)?;
    let check = |pixels: &[u8], width: usize, points: &[(usize, usize, [u8; 4])]| {
        for &(x, y, expected) in points {
            let found = pixel(pixels, width, x, y);
            if found != Some(expected) {
                return Err(format!("({x}, {y}): {found:?}, expected {expected:?}").into());
            }
        }
        TestResult::Ok(())
    };
    // Full page at 2×: each patch is 100 px wide; sample its center.
    let pixels = document.render(0, Rotation::None, clip((400, 200), 0, 0, 400, 200))?;
    let centers: Vec<_> = (0..)
        .zip(PATCHES)
        .map(|(index, (_, rgba))| (index * 100 + 50, 100, rgba))
        .collect();
    check(&pixels, 400, &centers)?;
    // Turned half way the patches read right to left.
    let pixels = document.render(0, Rotation::Half, clip((400, 200), 0, 0, 400, 200))?;
    let reversed: Vec<_> = (0..)
        .zip(PATCHES.iter().rev())
        .map(|(index, (_, rgba))| (index * 100 + 50, 100, *rgba))
        .collect();
    check(&pixels, 400, &reversed)?;
    // A tile from x = 80 to 320 crosses all four patches (borders at 100, 200, 300).
    let pixels = document.render(0, Rotation::None, clip((400, 200), 80, 60, 240, 40))?;
    let in_tile: Vec<_> = [10, 70, 170, 230]
        .into_iter()
        .zip(PATCHES)
        .map(|(x, (_, rgba))| (x, 20, rgba))
        .collect();
    check(&pixels, 240, &in_tile)
}
