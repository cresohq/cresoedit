//! A font file that is damaged costs its glyphs, not the application.

use std::borrow::Cow;

use gpui::{Bounds, FontRun, PlatformTextSystem as _, RenderGlyphParams, font, point, px};

use crate::CosmicTextSystem;

const LILEX: &[u8] = include_bytes!("../../../test-fonts/lilex/Lilex-Regular.ttf");

/// Loads `data` and draws a line with it, as a window does. Errors are fine.
fn draw_with(data: Vec<u8>) {
    let text_system = CosmicTextSystem::new_without_system_fonts("Lilex");
    let _ = text_system.add_fonts(vec![Cow::Owned(data)]);
    for name in text_system.all_font_names() {
        let Ok(font_id) = text_system.font_id(&font(name)) else {
            continue;
        };
        assert!(text_system.font_metrics(font_id).units_per_em > 0);
        let text = "fn main() -> Agáfl != 1";
        let run = FontRun {
            len: text.len(),
            font_id,
        };
        let line = text_system.layout_line(text, px(14.), &[run]);
        for (run, glyph) in line
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(move |glyph| (run, glyph)))
        {
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: glyph.id,
                font_size: px(14.),
                subpixel_variant: point(0, 0),
                scale_factor: 1.,
                is_emoji: glyph.is_emoji,
                subpixel_rendering: false,
                dilation: 0,
            };
            let _ = text_system.advance(run.font_id, glyph.id);
            let bounds = text_system.glyph_raster_bounds(&params);
            if let Ok(bounds) = bounds
                && bounds != Bounds::default()
            {
                let _ = text_system.rasterize_glyph(&params, bounds);
            }
        }
    }
}

fn read(data: &[u8], at: usize) -> usize {
    data.get(at..at + 4)
        .and_then(|bytes| bytes.try_into().ok())
        .map_or(0, u32::from_be_bytes) as usize
}

/// The offset and length of a table of the font in `data`.
fn table(data: &[u8], tag: &[u8; 4]) -> (usize, usize) {
    (12..)
        .step_by(16)
        .take(64)
        .find(|at| data.get(*at..at + 4) == Some(tag))
        .map(|at| (read(data, at + 8), read(data, at + 12)))
        .expect("the font has the table")
}

#[test]
fn a_font_file_that_ends_early_costs_only_its_glyphs() {
    for length in (0..LILEX.len()).step_by(LILEX.len() / 40) {
        draw_with(LILEX[..length].to_vec());
    }
}

#[test]
fn an_outline_without_points_is_left_out() {
    let mut data = LILEX.to_vec();
    let (glyf, _) = table(&data, b"glyf");
    let (loca, length) = table(&data, b"loca");
    let (head, _) = table(&data, b"head");
    let long_offsets = data[head + 51] == 1;
    let glyphs: Vec<_> = if long_offsets {
        (0..length / 4)
            .map(|index| read(&data, loca + 4 * index))
            .collect()
    } else {
        (0..length / 2)
            .map(|index| {
                2 * usize::from(u16::from_be_bytes([
                    data[loca + 2 * index],
                    data[loca + 2 * index + 1],
                ]))
            })
            .collect()
    };
    let mut changed = 0;
    for outline in glyphs.windows(2).filter(|glyph| glyph[0] < glyph[1]) {
        // The count of contours, negative for a glyph made of others.
        let contours = &mut data[glyf + outline[0]..][..2];
        if contours[0] < 0x80 {
            contours.copy_from_slice(&[0, 0]);
            changed += 1;
        }
    }
    assert!(changed > 100, "the font has outlines");
    draw_with(data);
}

#[test]
fn a_family_keeps_the_faces_whose_files_are_still_there() -> anyhow::Result<()> {
    let text_system = CosmicTextSystem::new_without_system_fonts("Lilex");
    let file = std::env::temp_dir().join(format!("removed-font-{}.ttf", std::process::id()));
    std::fs::write(
        &file,
        include_bytes!("../../../test-fonts/lilex/Lilex-Bold.ttf"),
    )?;
    let loaded = text_system
        .0
        .write()
        .font_system
        .db_mut()
        .load_font_file(&file);
    std::fs::remove_file(&file)?;
    loaded?;
    assert!(text_system.font_id(&font("Lilex")).is_err(), "it is gone");

    text_system.add_fonts(vec![Cow::Borrowed(LILEX)])?;
    text_system.font_id(&font("Lilex"))?;
    Ok(())
}
