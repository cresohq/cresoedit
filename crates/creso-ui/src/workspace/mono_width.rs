//! The width of one monospace character, for views that lay out a character grid (custom editor
//! tabs and table views).

use creso_kit::{FontFeatures, SharedString, Window, px};

/// The font size the grid views draw their cells at.
const FONT_SIZE: f32 = 13.0;

/// Measures one monospace character of `family` at the grid views' font size.
pub(in crate::workspace) fn measure_char_width(
    window: &Window,
    family: &SharedString,
) -> Option<f32> {
    const SAMPLE: &str = "0000000000";
    let run = creso_kit::TextRun {
        len: SAMPLE.len(),
        font: creso_kit::Font {
            features: FontFeatures::disable_ligatures(),
            ..creso_kit::font(family.clone())
        },
        color: creso_kit::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(SAMPLE.into(), px(FONT_SIZE), &[run], None);
    let width = f32::from(line.width()) / 10.0;
    (width.is_finite() && width > 0.0).then_some(width)
}
