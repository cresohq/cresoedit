//! The cells on screen: only the visible rows and columns are built, each from a value read
//! out of the rope for this frame.

use std::ops::Range;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement as _, ParentElement as _, SharedString, Styled as _, div, px,
};

use super::layout::{CELL_PADDING, Columns, FONT_SIZE, HEADER_HEIGHT, ROW_HEIGHT, column_name};
use super::selection::{Cell, Selection};

/// How a cell is drawn beyond its text (workbook cells; CSV cells stay plain).
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent text styles of one cell"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct CellStyle {
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    /// Numbers and dates sit at the right edge.
    pub(super) right: bool,
    /// Drawn muted (a formula result that may be out of date).
    pub(super) muted: bool,
}

/// One shown row: its index among the shown rows, its record, and the visible cells' text
/// (with their styles, or none for plain cells).
pub(super) struct ShownRow {
    pub(super) index: usize,
    pub(super) record: usize,
    pub(super) cells: Vec<String>,
    pub(super) styles: Vec<CellStyle>,
}

/// What the grid shows this frame.
pub(super) struct GridModel<'a> {
    pub(super) columns: &'a Columns,
    pub(super) visible: Range<usize>,
    pub(super) gutter: f32,
    pub(super) scroll_x: f32,
    pub(super) top: usize,
    /// Column names from the header row (visible columns only), or `None` for A, B, C.
    pub(super) names: Option<Vec<String>>,
    pub(super) rows: Vec<ShownRow>,
    pub(super) selection: Selection,
    pub(super) focused: bool,
    pub(super) found: Option<Cell>,
    pub(super) family: SharedString,
}

impl GridModel<'_> {
    /// Left edge of the first visible column relative to the cell area.
    fn first_x(&self) -> f32 {
        self.columns.x(self.visible.start) - self.scroll_x
    }

    /// Where cell (`index`, `column`) sits in the cell area (left, top).
    pub(super) fn cell_origin(&self, index: usize, column: usize) -> Option<(f32, f32)> {
        let row = index.checked_sub(self.top)?;
        #[expect(clippy::cast_precision_loss, reason = "a screenful of rows")]
        let y = row as f32 * ROW_HEIGHT;
        Some((self.columns.x(column) - self.scroll_x, y))
    }
}

fn cell_box(width: f32, height: f32, border: Hsla) -> gpui_kit::Div {
    div()
        .flex_shrink_0()
        .w(px(width))
        .h(px(height))
        .px(px(CELL_PADDING))
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .border_r_1()
        .border_b_1()
        .border_color(border)
}

/// Applies a workbook cell's text style.
fn styled_cell(mut element: gpui_kit::Div, style: CellStyle, muted: Hsla) -> gpui_kit::Div {
    if style.bold {
        element = element.font_weight(gpui_kit::FontWeight::BOLD);
    }
    if style.italic {
        element = element.italic();
    }
    if style.underline {
        element = element.underline();
    }
    if style.right {
        element = element.justify_end();
    }
    if style.muted {
        element = element.text_color(muted);
    }
    element
}

/// The column header strip (scrolled with the cells).
pub(super) fn render_header(model: &GridModel<'_>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (_, selected_columns) = model.selection.block();
    let cells = model.visible.clone().map(|column| {
        let name = model
            .names
            .as_ref()
            .and_then(|names| names.get(column - model.visible.start))
            .cloned()
            .unwrap_or_else(|| column_name(column));
        let selected = selected_columns.contains(&column);
        cell_box(model.columns.width(column), HEADER_HEIGHT, theme.border)
            .bg(if selected {
                theme.secondary_active
            } else {
                theme.secondary
            })
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(theme.foreground)
            .child(name)
    });
    div()
        .absolute()
        .top_0()
        .left(px(model.first_x()))
        .flex()
        .children(cells)
        .into_any_element()
}

/// The rows of cells (scrolled horizontally), relative to the cell area.
pub(super) fn render_rows(model: &GridModel<'_>, cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    let border = theme.border.opacity(0.6);
    let selection_bg = theme.selection;
    let multi = model.selection.anchor.is_some();
    model
        .rows
        .iter()
        .filter_map(|row| {
            let (_, y) = model.cell_origin(row.index, model.visible.start)?;
            let cells = model.visible.clone().zip(&row.cells).enumerate().map(
                |(offset, (column, text))| {
                    let cell = (row.index, column);
                    let mut element = cell_box(model.columns.width(column), ROW_HEIGHT, border);
                    if model.found == Some(cell) {
                        element = element.bg(theme.warning.opacity(0.35));
                    } else if multi && model.selection.contains(cell) {
                        element = element.bg(selection_bg);
                    }
                    if let Some(style) = row.styles.get(offset) {
                        element = styled_cell(element, *style, theme.muted_foreground);
                    }
                    element.child(text.clone())
                },
            );
            Some(
                div()
                    .absolute()
                    .top(px(y))
                    .left(px(model.first_x()))
                    .flex()
                    .font_family(model.family.clone())
                    .text_size(px(FONT_SIZE))
                    .text_color(theme.foreground)
                    .children(cells)
                    .into_any_element(),
            )
        })
        .collect()
}

/// The row numbers (records counted from 1, as in the file).
pub(super) fn render_gutter(model: &GridModel<'_>, cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    let (selected_rows, _) = model.selection.block();
    model
        .rows
        .iter()
        .filter_map(|row| {
            let (_, y) = model.cell_origin(row.index, 0)?;
            let selected = selected_rows.contains(&row.index);
            Some(
                div()
                    .absolute()
                    .top(px(y))
                    .left_0()
                    .w(px(model.gutter))
                    .h(px(ROW_HEIGHT))
                    .px(px(CELL_PADDING))
                    .flex()
                    .items_center()
                    .justify_end()
                    .border_r_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(if selected {
                        theme.secondary_active
                    } else {
                        theme.secondary
                    })
                    .font_family(model.family.clone())
                    .text_size(px(FONT_SIZE - 1.0))
                    .text_color(theme.muted_foreground)
                    .child((row.record + 1).to_string())
                    .into_any_element(),
            )
        })
        .collect()
}

/// The outline of the active cell.
pub(super) fn render_active(model: &GridModel<'_>, cx: &App) -> Option<AnyElement> {
    let (index, column) = model.selection.active;
    if !model.rows.iter().any(|row| row.index == index) {
        return None;
    }
    let (x, y) = model.cell_origin(index, column)?;
    let theme = cx.theme();
    let color = if model.focused {
        theme.primary
    } else {
        theme.muted_foreground
    };
    Some(
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(model.columns.width(column)))
            .h(px(ROW_HEIGHT))
            .border_2()
            .border_color(color)
            .into_any_element(),
    )
}
