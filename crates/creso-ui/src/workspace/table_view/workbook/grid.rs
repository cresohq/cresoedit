//! The cell grid of a workbook tab: only the visible rows and columns are built, with the
//! shared table layout, keyboard actions, scrolling, and mouse selection.

use std::cell::Cell as StdCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    Action, AnyElement, Bounds, Context, Div, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, ScrollEvent, SharedString,
    Stateful, Styled as _, Window, div, px,
};

use super::super::layout::{self, Columns, HEADER_HEIGHT, Hit, ROW_HEIGHT};
use super::super::rows::{self, CellStyle, GridModel, ShownRow};
use super::super::selection::Motion;
use super::super::{
    TABLE_CONTEXT, TableClearCells, TableCopy, TableCut, TableDown, TableEditCell, TableEnd,
    TableEscape, TableFind, TableLeft, TableNextCell, TablePageDown, TablePageUp, TablePaste,
    TablePreviousCell, TableRedo, TableRight, TableRowEnd, TableRowStart, TableSelectAll,
    TableSelectDown, TableSelectEnd, TableSelectLeft, TableSelectPageDown, TableSelectPageUp,
    TableSelectRight, TableSelectRowEnd, TableSelectRowStart, TableSelectStart, TableSelectUp,
    TableStart, TableUndo, TableUp,
};
use super::{SheetGrid, WorkbookView};

/// Lets action `A` move the active cell by `motion` (selecting with `extend`).
fn on_motion<A: Action>(
    base: Stateful<Div>,
    motion: Motion,
    extend: bool,
    cx: &Context<'_, WorkbookView>,
) -> Stateful<Div> {
    base.on_action(cx.listener(move |this, _: &A, _, cx| this.move_selection(motion, extend, cx)))
}

impl WorkbookView {
    /// The grid with its layers and handlers.
    pub(super) fn render_grid(
        &self,
        grid: &SheetGrid,
        family: SharedString,
        focused: bool,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let (columns, gutter, area_width) = self.geometry(grid);
        let visible = columns.visible(grid.scroll_x, area_width);
        let model = GridModel {
            visible: visible.clone(),
            gutter,
            scroll_x: grid.scroll_x,
            top: grid.top,
            names: None,
            rows: self.shown_rows(grid, visible),
            selection: grid.selection,
            focused,
            found: None,
            family,
            columns: &columns,
        };
        let layers = self.render_layers(grid, &model, cx);
        let measured = Rc::new(StdCell::new(self.viewport));
        let weak = cx.entity().downgrade();
        let base = div()
            .id(("workbook-grid", self.doc_id.raw()))
            .key_context(TABLE_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden();
        Self::with_actions(base, cx)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .children(layers)
            .on_prepaint(move |bounds: Bounds<Pixels>, _, cx| {
                let next = [
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ];
                let previous = measured.get();
                if previous
                    .iter()
                    .zip(next)
                    .any(|(a, b)| (a - b).abs() >= 0.01)
                {
                    measured.set(next);
                    // A notify while the window draws is dropped with the frame's dirty
                    // views; update the view after the frame instead.
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |view, cx| view.set_viewport(next, cx));
                    });
                }
            })
            .into_any_element()
    }

    fn render_layers(
        &self,
        grid: &SheetGrid,
        model: &GridModel<'_>,
        cx: &Context<'_, Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.theme();
        let empty = (model.rows.is_empty() && grid.rows.is_filtered()).then(|| {
            div()
                .absolute()
                .top(px(HEADER_HEIGHT + 12.0))
                .left(px(model.gutter + 12.0))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("No rows match the filter.")
        });
        let cells = div()
            .absolute()
            .top(px(HEADER_HEIGHT))
            .left(px(model.gutter))
            .right_0()
            .bottom_0()
            .overflow_hidden()
            .children(rows::render_rows(model, cx))
            .children(rows::render_active(model, cx))
            .children(self.render_cell_editor(model, cx));
        let header = div()
            .absolute()
            .top_0()
            .left(px(model.gutter))
            .right_0()
            .h(px(HEADER_HEIGHT))
            .overflow_hidden()
            .text_size(px(layout::FONT_SIZE))
            .child(rows::render_header(model, cx));
        let gutter = div()
            .absolute()
            .top(px(HEADER_HEIGHT))
            .left_0()
            .w(px(model.gutter))
            .bottom_0()
            .overflow_hidden()
            .children(rows::render_gutter(model, cx));
        let corner = div()
            .absolute()
            .top_0()
            .left_0()
            .w(px(model.gutter))
            .h(px(HEADER_HEIGHT))
            .border_r_1()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.secondary);
        let thumb = layout::vertical_thumb(
            grid.rows.len(),
            self.visible_rows(),
            grid.top,
            self.viewport[3],
        )
        .map(|(top, height)| {
            div()
                .absolute()
                .right(px(2.0))
                .top(px(top))
                .w(px(6.0))
                .h(px(height))
                .rounded_full()
                .bg(theme.muted_foreground.opacity(0.35))
        });
        let mut layers = vec![
            cells.into_any_element(),
            header.into_any_element(),
            gutter.into_any_element(),
            corner.into_any_element(),
        ];
        layers.extend(empty.map(IntoElement::into_any_element));
        layers.extend(thumb.map(IntoElement::into_any_element));
        layers
    }

    fn with_actions(base: Stateful<Div>, cx: &Context<'_, Self>) -> Stateful<Div> {
        let base = on_motion::<TableLeft>(base, Motion::Left, false, cx);
        let base = on_motion::<TableRight>(base, Motion::Right, false, cx);
        let base = on_motion::<TableUp>(base, Motion::Up, false, cx);
        let base = on_motion::<TableDown>(base, Motion::Down, false, cx);
        let base = on_motion::<TableSelectLeft>(base, Motion::Left, true, cx);
        let base = on_motion::<TableSelectRight>(base, Motion::Right, true, cx);
        let base = on_motion::<TableSelectUp>(base, Motion::Up, true, cx);
        let base = on_motion::<TableSelectDown>(base, Motion::Down, true, cx);
        let base = on_motion::<TablePageUp>(base, Motion::PageUp, false, cx);
        let base = on_motion::<TablePageDown>(base, Motion::PageDown, false, cx);
        let base = on_motion::<TableSelectPageUp>(base, Motion::PageUp, true, cx);
        let base = on_motion::<TableSelectPageDown>(base, Motion::PageDown, true, cx);
        let base = on_motion::<TableRowStart>(base, Motion::RowStart, false, cx);
        let base = on_motion::<TableRowEnd>(base, Motion::RowEnd, false, cx);
        let base = on_motion::<TableSelectRowStart>(base, Motion::RowStart, true, cx);
        let base = on_motion::<TableSelectRowEnd>(base, Motion::RowEnd, true, cx);
        let base = on_motion::<TableStart>(base, Motion::Start, false, cx);
        let base = on_motion::<TableEnd>(base, Motion::End, false, cx);
        let base = on_motion::<TableSelectStart>(base, Motion::Start, true, cx);
        let base = on_motion::<TableSelectEnd>(base, Motion::End, true, cx);
        base.on_action(cx.listener(|this, _: &TableSelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &TableEditCell, window, cx| {
                this.start_edit(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TableNextCell, _, cx| {
                this.move_selection(Motion::Right, false, cx);
            }))
            .on_action(cx.listener(|this, _: &TablePreviousCell, _, cx| {
                this.move_selection(Motion::Left, false, cx);
            }))
            .on_action(cx.listener(|this, _: &TableClearCells, _, cx| this.clear_cells(cx)))
            .on_action(cx.listener(|this, _: &TableCopy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &TableCut, _, cx| this.cut(cx)))
            .on_action(cx.listener(|this, _: &TablePaste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &TableUndo, window, cx| this.undo(false, window, cx)))
            .on_action(cx.listener(|this, _: &TableRedo, window, cx| this.undo(true, window, cx)))
            .on_action(cx.listener(|this, _: &TableFind, window, cx| this.open_filter(window, cx)))
            .on_action(cx.listener(|this, _: &TableEscape, _, cx| {
                let cleared = this
                    .grid_mut()
                    .is_some_and(|grid| grid.selection.anchor.take().is_some());
                if cleared || this.notice.take().is_some() {
                    cx.notify();
                }
            }))
    }

    /// The rows on screen with the text and style of their visible cells.
    fn shown_rows(&self, grid: &SheetGrid, visible: Range<usize>) -> Vec<ShownRow> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        let end = (grid.top + self.visible_rows() + 1).min(grid.rows.len());
        (grid.top..end)
            .filter_map(|index| {
                let record = grid.rows.record(index)?;
                let row = u32::try_from(record).ok()?;
                let (cells, styles) = visible
                    .clone()
                    .map(|column| {
                        let shown = u32::try_from(column)
                            .ok()
                            .and_then(|column| session.display(self.active, row, column));
                        shown.map_or_else(
                            || (String::new(), CellStyle::default()),
                            |shown| {
                                let look = shown.look;
                                (
                                    layout::cell_text(&shown.text),
                                    CellStyle {
                                        bold: look.bold,
                                        italic: look.italic,
                                        underline: look.underline,
                                        right: look.number,
                                        muted: look.stale,
                                    },
                                )
                            },
                        )
                    })
                    .unzip();
                Some(ShownRow {
                    index,
                    record,
                    cells,
                    styles,
                })
            })
            .collect()
    }

    pub(super) fn visible_rows(&self) -> usize {
        layout::visible_rows(self.viewport[3])
    }

    fn max_top(&self, grid: &SheetGrid) -> usize {
        grid.rows.len().saturating_sub(self.visible_rows())
    }

    /// (columns, gutter width, cell area width) of a sheet's grid.
    fn geometry(&self, grid: &SheetGrid) -> (Columns, f32, f32) {
        let char_width = self.char_width.as_ref().map_or(8.0, |(_, width)| *width);
        let mut widths = grid.widths.clone();
        widths.resize(self.column_total(), layout::MAX_SIZED_CHARS / 6);
        let columns = Columns::sized(&widths, char_width);
        let gutter = layout::gutter_width(self.row_total(self.active), char_width);
        (columns, gutter, (self.viewport[2] - gutter).max(0.0))
    }

    fn set_viewport(&mut self, viewport: [f32; 4], cx: &mut Context<'_, Self>) {
        self.viewport = viewport;
        let visible = self.visible_rows();
        if let Some(grid) = self.grid_mut() {
            grid.top = grid.top.min(grid.rows.len().saturating_sub(visible));
        }
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        cx.stop_propagation();
        let Some(grid) = self.grid() else {
            return;
        };
        let delta = event.delta.pixel_delta(px(ROW_HEIGHT));
        let max = self.max_top(grid);
        let (columns, _, width) = self.geometry(grid);
        let max_x = (columns.total_width() - width).max(0.0);
        let Some(grid) = self.grid_mut() else {
            return;
        };
        let next = layout::scrolled(
            grid.top,
            -f32::from(delta.y),
            &mut grid.scroll_remainder,
            max,
        );
        let scroll_x = (grid.scroll_x - f32::from(delta.x)).clamp(0.0, max_x);
        if next != grid.top || (scroll_x - grid.scroll_x).abs() > f32::EPSILON {
            grid.top = next;
            grid.scroll_x = scroll_x;
            cx.notify();
        }
    }

    /// Scrolls so the active cell is on screen.
    pub(super) fn reveal_active(&mut self) {
        let visible = self.visible_rows();
        let Some(grid) = self.grid() else {
            return;
        };
        let (index, column) = grid.selection.active;
        let max = self.max_top(grid);
        let (columns, _, width) = self.geometry(grid);
        let scroll_x = columns
            .reveal(grid.scroll_x, column, width)
            .clamp(0.0, (columns.total_width() - width).max(0.0));
        if let Some(grid) = self.grid_mut() {
            grid.top = layout::reveal_row(grid.top, visible, index).min(max);
            grid.scroll_x = scroll_x;
        }
    }

    fn hit(&self, position: gpui_kit::Point<Pixels>) -> Option<Hit> {
        let grid = self.grid()?;
        let (columns, gutter, _) = self.geometry(grid);
        let x = f32::from(position.x) - self.viewport[0];
        let y = f32::from(position.y) - self.viewport[1];
        Some(layout::hit_test(
            (x, y),
            &columns,
            gutter,
            grid.scroll_x,
            grid.top,
            grid.rows.len(),
        ))
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.editing.is_some() {
            self.commit_edit(None, true, window, cx);
        }
        self.focus.focus(window, cx);
        let Some(hit) = self.hit(event.position) else {
            return;
        };
        let extend = event.modifiers.shift;
        let columns = self.column_total();
        let mut edit = false;
        if let Some(grid) = self.grid_mut() {
            let last_row = grid.rows.len().saturating_sub(1);
            let selection = &mut grid.selection;
            match hit {
                Hit::Corner => selection.select_all(grid.rows.len(), columns),
                Hit::Column(column) => {
                    let from = if extend {
                        selection.anchor.unwrap_or(selection.active).1
                    } else {
                        column
                    };
                    selection.anchor = Some((last_row, from));
                    selection.active = (0, column);
                }
                Hit::Row(row) => {
                    let from = if extend {
                        selection.anchor.unwrap_or(selection.active).0
                    } else {
                        row
                    };
                    selection.anchor = Some((from, columns - 1));
                    selection.active = (row, 0);
                }
                Hit::Cell(cell) => {
                    selection.move_to(cell, extend);
                    self.dragging = true;
                    edit = event.click_count == 2 && !extend;
                }
            }
        }
        if edit {
            self.start_edit(None, window, cx);
        }
        cx.notify();
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.dragging || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if let Some(Hit::Cell(cell)) = self.hit(event.position)
            && let Some(grid) = self.grid_mut()
            && cell != grid.selection.active
        {
            grid.selection.move_to(cell, true);
            cx.notify();
        }
    }
}
