//! One row of the terminal grid: styled spans plus cursor, selection, links, and find matches.

use std::ops::Range;

use creso_core::theme::TerminalAnsiPalette;
use creso_kit::{Div, Hsla, ParentElement, Pixels, Styled, div, px, rgb};
use creso_terminal::{TerminalColor, TerminalRow};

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

/// Draws grid row `row_idx`: its styled spans plus cursor, selection, links, and find matches.
///
/// Each cell gets the width of the columns it covers, so a wide glyph takes two and the text
/// after it stays on the emulator's columns.
pub(super) fn render_terminal_row(
    row_idx: u16,
    row: &TerminalRow,
    overlays: RowOverlays<'_>,
    style: &TerminalRowStyle<'_>,
) -> Div {
    let RowOverlays {
        cursor_col,
        selected_cols,
        ..
    } = overlays;
    let TerminalRowStyle {
        default_text,
        default_surface,
        metrics,
        palette,
        ..
    } = *style;
    let mut row_div = div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(metrics.row_height(row_idx)))
        .w_full()
        .whitespace_nowrap();

    let mut col_offset = 0usize;
    let mut cursor_drawn = false;
    let sel_start = selected_cols.map(|(s, _)| usize::from(s));
    let sel_end = selected_cols.map(|(_, e)| usize::from(e));

    let mut next_char = 0usize;
    for span in &row.spans {
        let span_first_char = next_char;
        next_char += if span.text.is_ascii() {
            span.text.len()
        } else {
            span.text.chars().count()
        };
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

        for cell in row.cells.cells(&span.text, span_first_char) {
            let cols = cell.col..cell.col + cell.width;
            let overlay = cell_overlay(&cols, &overlays);
            let (glyph_color, fill_color) = overlay.colors(fg, bg, style);
            row_div = row_div.child(terminal_text(
                cells_width(metrics, cell.col, cell.width),
                glyph_color,
                fill_color,
                cell.text.to_owned(),
                span.text_style.bold,
                overlay.is_url || span.text_style.underline,
                overlay.is_url,
            ));
            cursor_drawn |= overlay.is_cursor;
            col_offset = cols.end;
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

/// What covers one cell spanning the columns `cols` (two for a wide glyph).
#[derive(Debug, Default, PartialEq, Eq)]
struct CellOverlay {
    is_cursor: bool,
    is_selected: bool,
    is_url: bool,
    /// `Some(current)` when a find match covers the cell.
    find_hit: Option<bool>,
}

impl CellOverlay {
    /// Glyph and fill color of a cell whose span draws `fg` on `bg`.
    const fn colors(&self, fg: Hsla, bg: Hsla, style: &TerminalRowStyle<'_>) -> (Hsla, Hsla) {
        let fg = if self.is_url { style.link_text } else { fg };
        if self.is_cursor {
            (style.cursor_text, style.cursor_surface)
        } else if self.is_selected {
            (fg, style.selection_surface)
        } else if let Some(current) = self.find_hit {
            let surface = if current {
                style.current_match_surface
            } else {
                style.match_surface
            };
            (fg, surface)
        } else {
            (fg, bg)
        }
    }
}

/// An overlay covers a cell when it touches any of the cell's columns.
fn cell_overlay(cols: &Range<usize>, overlays: &RowOverlays<'_>) -> CellOverlay {
    let selected = overlays
        .selected_cols
        .map(|(first, last)| (usize::from(first), usize::from(last)));
    CellOverlay {
        is_cursor: overlays.cursor_col.is_some_and(|col| cols.contains(&col)),
        is_selected: selected.is_some_and(|(first, last)| first < cols.end && last >= cols.start),
        is_url: overlays.url_hits.iter().any(|hit| {
            usize::from(hit.start_col) < cols.end && usize::from(hit.end_col) >= cols.start
        }),
        find_hit: overlays
            .find_hits
            .iter()
            .find(|(start, end, _)| *start < cols.end && *end > cols.start)
            .map(|(_, _, current)| *current),
    }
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
        cell = cell.font_weight(creso_kit::FontWeight::BOLD);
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
mod tests;
