//! One row of the terminal grid: styled spans plus cursor, selection, links, and find matches.

use creso_core::theme::TerminalAnsiPalette;
use creso_terminal::{TerminalColor, TerminalSpan};
use gpui_kit::{Div, Hsla, ParentElement, Pixels, Styled, div, px, rgb};

use super::find::RowHit;
use super::grid::TerminalGridMetrics;
use super::urls::TerminalUrlHit;

pub(super) struct TerminalRowStyle<'a> {
    pub(super) default_text: Hsla,
    pub(super) default_surface: Hsla,
    pub(super) cursor_surface: Hsla,
    pub(super) cursor_text: Hsla,
    pub(super) selection_surface: Hsla,
    pub(super) match_surface: Hsla,
    pub(super) current_match_surface: Hsla,
    pub(super) link_text: Hsla,
    /// Cell edges shared with hit-testing (see [`TerminalGridMetrics::col_edge`]).
    pub(super) metrics: TerminalGridMetrics,
    pub(super) palette: &'a TerminalAnsiPalette,
}

/// What a row draws over its text: cursor, selection, links, and find matches.
#[derive(Clone, Copy)]
pub(super) struct RowOverlays<'a> {
    pub(super) cursor_col: Option<usize>,
    pub(super) selected_cols: Option<(u16, u16)>,
    pub(super) url_hits: &'a [TerminalUrlHit],
    pub(super) find_hits: &'a [RowHit],
}

/// Resolves a [`TerminalColor`] into a GPUI [`Hsla`] color using an ANSI 16/256/RGB palette.
fn resolve_terminal_color(
    color: TerminalColor,
    default_color: Hsla,
    palette: &TerminalAnsiPalette,
) -> Hsla {
    match color {
        TerminalColor::Default => default_color,
        TerminalColor::Rgb(r, g, b) => {
            let packed = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
            rgb(packed).into()
        }
        TerminalColor::Indexed(idx) => indexed_ansi_color(idx, palette),
    }
}

fn indexed_ansi_color(idx: u8, palette: &TerminalAnsiPalette) -> Hsla {
    if let Some(hex) = palette.0.get(usize::from(idx)) {
        return rgb(*hex).into();
    }

    if (16..=231).contains(&idx) {
        let cube = idx - 16;
        let r = cube / 36;
        let g = (cube % 36) / 6;
        let b = cube % 6;
        let level = |v: u8| {
            if v == 0 {
                0_u32
            } else {
                55 + u32::from(v) * 40
            }
        };
        let packed = (level(r) << 16) | (level(g) << 8) | level(b);
        return rgb(packed).into();
    }

    let gray = 8 + u32::from(idx.saturating_sub(232)) * 10;
    let packed = (gray << 16) | (gray << 8) | gray;
    rgb(packed).into()
}

/// Painted width of `cols` cells starting at column `start`.
fn cells_width(metrics: TerminalGridMetrics, start: usize, cols: usize) -> Pixels {
    let start = u16::try_from(start).unwrap_or(u16::MAX);
    let cols = u16::try_from(cols).unwrap_or(u16::MAX);
    px(metrics.span_width(start, cols))
}

/// Draws grid row `row`: its styled spans plus cursor, selection, links, and find matches.
pub(super) fn render_terminal_row(
    row: u16,
    spans: &[TerminalSpan],
    overlays: RowOverlays<'_>,
    style: &TerminalRowStyle<'_>,
) -> Div {
    let RowOverlays {
        cursor_col,
        selected_cols,
        url_hits,
        find_hits,
    } = overlays;
    let TerminalRowStyle {
        default_text,
        default_surface,
        cursor_surface,
        cursor_text,
        selection_surface,
        match_surface,
        current_match_surface,
        link_text,
        metrics,
        palette,
    } = *style;
    let mut row_div = div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(metrics.row_height(row)))
        .w_full()
        .whitespace_nowrap();

    let mut col_offset = 0usize;
    let mut cursor_drawn = false;
    let sel_start = selected_cols.map(|(s, _)| usize::from(s));
    let sel_end = selected_cols.map(|(_, e)| usize::from(e));

    for span in spans {
        let fg_raw = resolve_terminal_color(span.fg, default_text, palette);
        let bg_raw = resolve_terminal_color(span.bg, default_surface, palette);
        let (fg, bg) = if span.inverse {
            (bg_raw, fg_raw)
        } else {
            (fg_raw, bg_raw)
        };

        if can_batch_span(&span.text, col_offset, &overlays) {
            let cols = span.text.len();
            row_div = row_div.child(terminal_text(
                cells_width(metrics, col_offset, cols),
                fg,
                bg,
                span.text.clone(),
                span.text_style.bold,
                span.text_style.underline,
                false,
            ));
            col_offset += cols;
            continue;
        }

        for ch in span.text.chars() {
            let is_cursor = cursor_col == Some(col_offset);
            let is_selected = cell_is_selected(col_offset, sel_start, sel_end);
            let is_url = u16::try_from(col_offset)
                .is_ok_and(|col| url_hits.iter().any(|hit| hit.contains_col(col)));
            let base_fg = if is_url { link_text } else { fg };
            let find_hit = find_hits
                .iter()
                .find(|(start, end, _)| (*start..*end).contains(&col_offset));
            let (glyph_color, fill_color) = if is_cursor {
                (cursor_text, cursor_surface)
            } else if is_selected {
                (base_fg, selection_surface)
            } else if let Some((_, _, current)) = find_hit {
                let surface = if *current {
                    current_match_surface
                } else {
                    match_surface
                };
                (base_fg, surface)
            } else {
                (base_fg, bg)
            };
            row_div = row_div.child(terminal_text(
                cells_width(metrics, col_offset, 1),
                glyph_color,
                fill_color,
                ch.to_string(),
                span.text_style.bold,
                is_url || span.text_style.underline,
                is_url,
            ));
            if is_cursor {
                cursor_drawn = true;
            }
            col_offset += 1;
        }
    }

    row_div = append_cursor_beyond_content(
        row_div,
        cursor_col,
        cursor_drawn,
        &mut col_offset,
        sel_start,
        sel_end,
        style,
    );
    append_trailing_selection(row_div, col_offset, sel_start, sel_end, style)
}

/// Draw plain monospace runs as a single text element. Keep individual cells for
/// Unicode and spans that need cursor, selection, or link styling.
fn can_batch_span(text: &str, start: usize, overlays: &RowOverlays<'_>) -> bool {
    let columns = start..start + text.len();
    text.len() > 1
        && text.is_ascii()
        && overlays
            .cursor_col
            .is_none_or(|cursor| !columns.contains(&cursor))
        && overlays.selected_cols.is_none_or(|(first, last)| {
            usize::from(last) < columns.start || usize::from(first) >= columns.end
        })
        && overlays.url_hits.iter().all(|link| {
            usize::from(link.end_col) < columns.start || usize::from(link.start_col) >= columns.end
        })
        && overlays
            .find_hits
            .iter()
            .all(|(first, end, _)| *end <= columns.start || *first >= columns.end)
}

const fn cell_is_selected(col: usize, sel_start: Option<usize>, sel_end: Option<usize>) -> bool {
    match (sel_start, sel_end) {
        (Some(start), Some(end)) => col >= start && col <= end,
        _ => false,
    }
}

fn terminal_text(
    width: Pixels,
    fg: Hsla,
    bg: Hsla,
    text: String,
    bold: bool,
    underline: bool,
    clickable: bool,
) -> Div {
    let mut cell = div()
        .w(width)
        .flex_shrink_0()
        .overflow_hidden()
        .text_color(fg)
        .bg(bg);
    if bold {
        cell = cell.font_weight(gpui_kit::FontWeight::BOLD);
    }
    if underline {
        cell = cell.underline();
    }
    if clickable {
        cell = cell.cursor_pointer();
    }
    cell.child(text)
}

fn empty_terminal_cell(width: Pixels, bg: Hsla, fg: Option<Hsla>) -> Div {
    let mut cell = div()
        .w(width)
        .flex_shrink_0()
        .overflow_hidden()
        .bg(bg)
        .child(" ");
    if let Some(fg) = fg {
        cell = cell.text_color(fg);
    }
    cell
}

fn append_cursor_beyond_content(
    mut row_div: Div,
    cursor_col: Option<usize>,
    cursor_drawn: bool,
    col_offset: &mut usize,
    sel_start: Option<usize>,
    sel_end: Option<usize>,
    style: &TerminalRowStyle<'_>,
) -> Div {
    let Some(c_col) = cursor_col else {
        return row_div;
    };
    if cursor_drawn {
        return row_div;
    }
    let pad = c_col.saturating_sub(*col_offset);
    for i in 0..pad {
        let col = *col_offset + i;
        let bg = if cell_is_selected(col, sel_start, sel_end) {
            style.selection_surface
        } else {
            style.default_surface
        };
        row_div = row_div.child(empty_terminal_cell(
            cells_width(style.metrics, col, 1),
            bg,
            None,
        ));
    }
    row_div = row_div.child(empty_terminal_cell(
        cells_width(style.metrics, c_col, 1),
        style.cursor_surface,
        Some(style.cursor_text),
    ));
    *col_offset = c_col + 1;
    row_div
}

fn append_trailing_selection(
    row_div: Div,
    col_offset: usize,
    sel_start: Option<usize>,
    sel_end: Option<usize>,
    style: &TerminalRowStyle<'_>,
) -> Div {
    let (Some(start), Some(end)) = (sel_start, sel_end) else {
        return row_div;
    };
    if end < col_offset {
        return row_div;
    }
    let from = col_offset.max(start);
    if from > end {
        return row_div;
    }
    let width = cells_width(style.metrics, from, end - from + 1);
    row_div.child(
        div()
            .w(width)
            .flex_shrink_0()
            .overflow_hidden()
            .bg(style.selection_surface),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal_panel::urls::TerminalLinkTarget;

    const fn overlays(
        cursor_col: Option<usize>,
        selected_cols: Option<(u16, u16)>,
    ) -> RowOverlays<'static> {
        RowOverlays {
            cursor_col,
            selected_cols,
            url_hits: &[],
            find_hits: &[],
        }
    }

    #[test]
    fn batches_plain_output_but_preserves_cell_overlays() {
        let text = "1000000000000";
        assert!(can_batch_span(text, 0, &overlays(Some(text.len()), None)));
        assert!(!can_batch_span(text, 0, &overlays(Some(4), None)));
        assert!(!can_batch_span(text, 5, &overlays(None, Some((3, 5)))));
        assert!(can_batch_span(text, 6, &overlays(None, Some((3, 5)))));
        assert!(!can_batch_span("序列", 0, &overlays(None, None)));

        let link = [TerminalUrlHit {
            start_col: 4,
            end_col: 8,
            target: TerminalLinkTarget::Url(String::from("https://example.com")),
        }];
        let with_link = RowOverlays {
            url_hits: &link,
            ..overlays(None, None)
        };
        assert!(!can_batch_span(text, 0, &with_link));
    }

    #[test]
    fn find_matches_split_a_batched_span_only_where_they_overlap() {
        let text = "hello world";
        let hits = [(6, 11, true)];
        let with_hits = RowOverlays {
            find_hits: &hits,
            ..overlays(None, None)
        };
        assert!(!can_batch_span(text, 0, &with_hits));
        // The span ends where the match starts, or starts where it ends.
        assert!(can_batch_span("hello ", 0, &with_hits));
        assert!(can_batch_span("!!", 11, &with_hits));
        // A match that runs to the end of the row.
        let to_end = [(3, usize::MAX, false)];
        let wrapped = RowOverlays {
            find_hits: &to_end,
            ..overlays(None, None)
        };
        assert!(!can_batch_span("abcdef", 0, &wrapped));
        assert!(can_batch_span("abc", 0, &wrapped));
    }
}
