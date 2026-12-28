//! Measures the monospace cell width of the terminal font from the live text system.

use creso_kit::{Font, FontFeatures, SharedString, TextRun, Window, black, font, px};

/// Sample used to average a monospace advance from the live text system.
const CHAR_WIDTH_SAMPLE: &str = "0000000000";

/// Measures the advance width of one monospace cell for `font_family` at `font_px`.
pub(super) fn measure_terminal_char_width(
    window: &Window,
    font_family: &str,
    font_px: f32,
) -> Option<f32> {
    if !font_px.is_finite() || font_px <= 0.0 || font_family.is_empty() {
        return None;
    }
    let sample = SharedString::from(CHAR_WIDTH_SAMPLE);
    let run = TextRun {
        len: sample.len(),
        // Same features as the painted grid (`view.rs`), so the advance matches the glyphs.
        font: Font {
            features: FontFeatures::disable_ligatures(),
            ..font(SharedString::from(font_family.to_owned()))
        },
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(sample, px(font_px), &[run], None);
    let total = f32::from(line.width());
    if !total.is_finite() || total <= 0.0 {
        return None;
    }
    let char_w = total / 10.0;
    if char_w.is_finite() && char_w > 0.0 {
        Some(char_w)
    } else {
        None
    }
}
