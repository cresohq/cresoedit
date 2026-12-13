//! The rows on screen: one monospace line per 16 bytes, highlighted with [`Marks`].

use creso_core::hex::{BYTES_PER_ROW, RowLayout};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, FontFeatures, HighlightStyle, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, StyledText, Window, div, px,
};

use super::geometry::{FONT_SIZE, PADDING_X, ROW_HEIGHT};
use super::marks::{Mark, Marks};

/// Measures one monospace character of `family` at the rows' font size.
pub(in crate::workspace) fn measure_char_width(
    window: &Window,
    family: &SharedString,
) -> Option<f32> {
    const SAMPLE: &str = "0000000000";
    let run = gpui_kit::TextRun {
        len: SAMPLE.len(),
        font: gpui_kit::Font {
            features: FontFeatures::disable_ligatures(),
            ..gpui_kit::font(family.clone())
        },
        color: gpui_kit::black(),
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

/// What the rows show.
pub(super) struct RowsModel<'a> {
    pub(super) len: u64,
    pub(super) top_row: u64,
    pub(super) rows: u64,
    /// Bytes from the first visible row on, or `None` while their pages load.
    pub(super) bytes: Option<&'a [u8]>,
    pub(super) marks: Marks,
    pub(super) focused: bool,
}

/// The row elements of `model`.
pub(super) fn render_rows(
    model: &RowsModel<'_>,
    family: &SharedString,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let style = |mark: Mark| {
        let (background, color) = match mark {
            Mark::Cursor if model.focused => (theme.primary, theme.primary_foreground),
            Mark::Cursor => (theme.muted_foreground.opacity(0.5), theme.foreground),
            Mark::CursorEcho => (theme.primary.opacity(0.22), theme.foreground),
            Mark::Selection => (theme.selection, theme.foreground),
            Mark::Match => (theme.warning.opacity(0.35), theme.foreground),
        };
        HighlightStyle {
            color: Some(color),
            background_color: Some(background),
            ..HighlightStyle::default()
        }
    };
    let layout = RowLayout::for_len(model.len);
    let last_row = model.len / BYTES_PER_ROW;
    let mut text = String::with_capacity(layout.width());
    let mut rows = Vec::new();
    for index in 0..model.rows {
        let row = model.top_row + index;
        if row > last_row {
            break;
        }
        let start = row * BYTES_PER_ROW;
        let count =
            usize::try_from(model.len.saturating_sub(start).min(BYTES_PER_ROW)).unwrap_or(0);
        let skip = usize::try_from(index * BYTES_PER_ROW).unwrap_or(usize::MAX);
        let bytes = model
            .bytes
            .and_then(|bytes| bytes.get(skip..skip.saturating_add(count)))
            .unwrap_or_default();
        layout.format_row(start, bytes, &mut text);
        let highlights = model.marks.row(layout, start);
        let styled = StyledText::new(SharedString::from(text.clone())).with_highlights(
            highlights
                .into_iter()
                .map(|(range, mark)| (range, style(mark))),
        );
        rows.push(
            div()
                .h(px(ROW_HEIGHT))
                .flex_shrink_0()
                .pl(px(PADDING_X))
                .whitespace_nowrap()
                .font_family(family.clone())
                .text_size(px(FONT_SIZE))
                .line_height(px(ROW_HEIGHT))
                .text_color(theme.foreground)
                .child(styled)
                .into_any_element(),
        );
    }
    rows
}
