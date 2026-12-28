// Modified for creso-kit; see kit/ORIGIN.md.
use gpui::{App, Font, Pixels, ShapedLine, SharedString, TextRun, TextStyle, Window, px};
use gpui_base::input::EditorLineNumberRenderer;

use crate::ActiveTheme as _;

/// The line numbers of the editor, in the theme's colors.
pub(crate) struct GutterLineNumbers;

impl EditorLineNumberRenderer for GutterLineNumbers {
    fn measure_line_numbers(
        &self,
        digit_count: usize,
        body_style: &TextStyle,
        window: &Window,
    ) -> (Pixels, Pixels) {
        let gap = px(6.);
        // Hidden line numbers need spacing but no font resolution or glyph metrics.
        if digit_count == 0 {
            return (px(0.), gap);
        }
        let font_size = body_style.font_size.to_pixels(window.rem_size());
        let font_id = window.text_system().resolve_font(&body_style.font());
        // A font's punctuation does not bound its digits, and proportional
        // digits can differ from each other. Every supported digit must fit.
        let width = "0123456789"
            .chars()
            .map(|digit| window.text_system().layout_width(font_id, font_size, digit))
            .fold(px(0.), Pixels::max)
            * digit_count;
        (width, gap)
    }

    fn shape_line_number(
        &self,
        number: usize,
        is_active: bool,
        body_style: &TextStyle,
        window: &Window,
        cx: &App,
    ) -> ShapedLine {
        let color = if is_active {
            cx.theme().foreground
        } else {
            cx.theme().muted_foreground
        };
        // Base aligns shaped advances, so padding would distort the label width.
        let label: SharedString = number.to_string().into();
        // Build only the shaping inputs; cloning TextStyle for every visible
        // line would also copy unrelated layout settings and shared handles.
        let run = TextRun {
            len: label.len(),
            font: Font {
                family: body_style.font_family.clone(),
                features: body_style.font_features.clone(),
                fallbacks: body_style.font_fallbacks.clone(),
                weight: body_style.font_weight,
                style: body_style.font_style,
            },
            color,
            // Body annotations describe editable text, not the gutter labels.
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(
            label,
            body_style.font_size.to_pixels(window.rem_size()),
            &[run],
            None,
        )
    }
}
