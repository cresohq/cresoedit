//! Tables that fit the width of the terminal.

use markdown::mdast::{AlignKind, Node, Table};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::{BORDER, TEXT, children, inline};
use crate::tui::wrap::Styled;

/// A column never gets narrower than this.
const MIN_COLUMN: usize = 5;

/// Formats `table`: columns as wide as their text, and narrower ones with wrapped cells when
/// they do not fit. A table that cannot fit at all lists its cells below each other.
pub(super) fn format(table: &Table, width: usize) -> Vec<Line<'static>> {
    let rows: Vec<Vec<Styled>> = table
        .children
        .iter()
        .enumerate()
        .map(|(index, row)| {
            children(row)
                .iter()
                .map(|cell| text_of(cell, index == 0))
                .collect()
        })
        .collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return Vec::new();
    }
    let separators = 3 * (columns - 1);
    if width < separators + MIN_COLUMN * columns {
        return stacked(&rows, width);
    }
    let natural: Vec<usize> = (0..columns)
        .map(|column| {
            let cells = rows.iter().filter_map(|row| row.get(column));
            cells.map(Styled::width).max().unwrap_or(0).max(1)
        })
        .collect();
    let widths = fit(natural, width - separators);
    let mut lines = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        lines.extend(format_row(row, &widths, &table.align));
        if index == 0 {
            let rule: Vec<String> = widths.iter().map(|width| "─".repeat(*width)).collect();
            lines.push(Line::from(Span::styled(rule.join("─┼─"), BORDER)));
        }
    }
    lines
}

fn text_of(cell: &Node, header: bool) -> Styled {
    let style = if header {
        TEXT.add_modifier(Modifier::BOLD)
    } else {
        TEXT
    };
    let mut lines = vec![Styled::default()];
    for child in children(cell) {
        inline(child, style, &mut lines);
    }
    lines.into_iter().next().unwrap_or_default()
}

/// Takes from the widest columns until all of them fit into `available`.
fn fit(mut widths: Vec<usize>, available: usize) -> Vec<usize> {
    let mut excess = widths.iter().sum::<usize>().saturating_sub(available);
    while excess > 0 {
        let widest = widths.iter().copied().max().unwrap_or(0);
        let next = widths
            .iter()
            .copied()
            .filter(|width| *width < widest)
            .max()
            .unwrap_or(0)
            .max(MIN_COLUMN);
        let count = widths
            .iter()
            .filter(|width| **width == widest)
            .count()
            .max(1);
        // Share what is missing among the widest, at most down to the next widest one.
        let step = widest.saturating_sub(next).min(excess.div_ceil(count));
        if step == 0 {
            break;
        }
        for width in widths.iter_mut().filter(|width| **width == widest) {
            let taken = step.min(excess);
            *width -= taken;
            excess -= taken;
        }
    }
    widths
}

fn format_row(row: &[Styled], widths: &[usize], align: &[AlignKind]) -> Vec<Line<'static>> {
    let cells: Vec<Vec<Line<'static>>> = widths
        .iter()
        .enumerate()
        .map(|(column, width)| row.get(column).map_or_default(|cell| cell.wrap(*width)))
        .collect();
    let height = cells.iter().map(Vec::len).max().unwrap_or(1);
    (0..height)
        .map(|line| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            for (column, (cell, width)) in cells.iter().zip(widths).enumerate() {
                if column > 0 {
                    spans.push(Span::styled(" │ ", BORDER));
                }
                let content = cell.get(line).cloned().unwrap_or_default();
                let free = width.saturating_sub(content.width());
                let left = match align.get(column) {
                    Some(AlignKind::Right) => free,
                    Some(AlignKind::Center) => free / 2,
                    _ => 0,
                };
                spans.push(Span::raw(" ".repeat(left)));
                spans.extend(content.spans);
                // Copied lines have no spaces at their end.
                if column + 1 < widths.len() {
                    spans.push(Span::raw(" ".repeat(free - left)));
                }
            }
            Line::from(spans)
        })
        .collect()
}

fn stacked(rows: &[Vec<Styled>], width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for row in rows {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        for cell in row.iter().filter(|cell| !cell.is_empty()) {
            lines.extend(cell.wrap(width));
        }
    }
    lines
}
