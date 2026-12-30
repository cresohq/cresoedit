//! Lists above and in place of the composer: suggestions and pickers.

use std::ops::Range;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem};

use super::picker::PickerState;
use super::render::{ACCENT, RULE_COLOR, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use super::suggest::Suggestions;
use super::wrap::Styled;
use crate::sanitize::sanitize_line;

/// Most entries of the suggestions shown at once.
const SUGGESTION_ROWS: usize = 8;
/// Most entries of a picker shown at once.
const PICKER_ROWS: usize = 10;

/// Rows of the suggestions with their border, at most `available`. Zero when they do not fit.
pub(super) fn suggestions_height(list: &Suggestions, available: u16) -> u16 {
    if list.is_empty() || available < 3 {
        return 0;
    }
    with_border(list.items.len().min(SUGGESTION_ROWS)).min(available)
}

/// Rows of the picker with its border.
pub(super) fn picker_height(picker: &PickerState) -> u16 {
    with_border(picker.items.len().min(PICKER_ROWS))
}

fn with_border(rows: usize) -> u16 {
    u16::try_from(rows + 2).unwrap_or(u16::MAX)
}

pub(super) fn render_suggestions(frame: &mut Frame<'_>, area: Rect, list: &Suggestions) {
    let rows: Vec<(&str, &str)> = list
        .items
        .iter()
        .map(|item| (item.label.as_str(), item.detail.as_str()))
        .collect();
    let title = Span::styled(
        format!(" {} ", list.title),
        Style::default().fg(TEXT_SECONDARY),
    );
    render_rows(frame, area, &rows, list.selected, title, RULE_COLOR);
}

pub(super) fn render_picker(frame: &mut Frame<'_>, area: Rect, picker: &PickerState) {
    let rows: Vec<(String, String)> = picker
        .items
        .iter()
        .map(|item| (sanitize_line(&item.label), sanitize_line(&item.detail)))
        .collect();
    let rows: Vec<(&str, &str)> = rows
        .iter()
        .map(|(label, detail)| (label.as_str(), detail.as_str()))
        .collect();
    let title = Span::styled(
        if picker.search.is_empty() {
            picker.kind.title().to_owned()
        } else {
            format!(" Search: {} ", sanitize_line(&picker.search))
        },
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    );
    render_rows(frame, area, &rows, Some(picker.selected), title, ACCENT);
}

/// Draws the part of `rows` around the highlighted one. The border tells which part it is when
/// there are more.
fn render_rows(
    frame: &mut Frame<'_>,
    area: Rect,
    rows: &[(&str, &str)],
    selected: Option<usize>,
    title: Span<'_>,
    border: Color,
) {
    let shown = window(
        rows.len(),
        selected,
        usize::from(area.height.saturating_sub(2)),
    );
    let label_width = |label: &str| Styled::new(label, Style::default()).width();
    let column = rows
        .iter()
        .map(|(label, _)| label_width(label))
        .max()
        .unwrap_or(0)
        .min(usize::from(area.width / 3))
        .clamp(12, 32);
    let visible = rows
        .iter()
        .enumerate()
        .skip(shown.start)
        .take(shown.len())
        .map(|(index, (label, detail))| {
            let (mark, label_style, detail_color) = if selected == Some(index) {
                let style = Style::default().fg(ACCENT).add_modifier(Modifier::BOLD);
                (super::glyphs::mark(), style, TEXT_SECONDARY)
            } else {
                ("  ", Style::default().fg(TEXT_PRIMARY), TEXT_MUTED)
            };
            let gap = column.saturating_sub(label_width(label)) + 2;
            ListItem::new(Line::from(vec![
                Span::styled(mark, label_style),
                Span::styled((*label).to_owned(), label_style),
                Span::raw(" ".repeat(gap)),
                Span::styled((*detail).to_owned(), Style::default().fg(detail_color)),
            ]))
        });
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border))
        .title(title);
    if shown.len() < rows.len() {
        let part = format!(" {}–{} of {} ↑/↓ ", shown.start + 1, shown.end, rows.len());
        let part = Span::styled(part, Style::default().fg(TEXT_SECONDARY));
        block = block.title_bottom(Line::from(part).right_aligned());
    }
    frame.render_widget(Clear, area);
    frame.render_widget(List::new(visible).block(block), area);
}

/// Which of `total` entries fit into `height` rows with the highlighted one among them.
fn window(total: usize, selected: Option<usize>, height: usize) -> Range<usize> {
    let end = selected
        .map_or(height, |index| height.max(index + 1))
        .min(total);
    end.saturating_sub(height)..end
}

#[cfg(test)]
mod tests {
    use super::window;

    #[test]
    fn the_highlighted_entry_is_always_visible() {
        for (total, selected, height, shown) in [
            (3, None, 8, 0..3),
            (20, None, 8, 0..8),
            (20, Some(7), 8, 0..8),
            (20, Some(8), 8, 1..9),
            (20, Some(19), 8, 12..20),
            (20, Some(3), 0, 4..4),
            (0, None, 8, 0..0),
        ] {
            assert_eq!(
                window(total, selected, height),
                shown,
                "{selected:?} of {total} in {height}"
            );
        }
    }
}
