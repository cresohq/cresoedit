//! The table tab's element tree: toolbar, find and filter bars, notice, and the grid with
//! its keyboard, mouse, and scroll handling.

use std::cell::Cell as StdCell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    Action, AnyElement, Bounds, Context, Div, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Render, ScrollEvent, SharedString,
    Stateful, Styled as _, Window, div, px,
};

use super::layout::{self, Columns, HEADER_HEIGHT, ROW_HEIGHT};
use super::rows::{self, GridModel, ShownRow};
use super::selection::Motion;
use super::toolbar::text_button;
use super::{
    Phase, TABLE_CONTEXT, TableClearCells, TableCopy, TableCut, TableDown, TableEditCell, TableEnd,
    TableEscape, TableFind, TableLeft, TableNextCell, TablePageDown, TablePageUp, TablePaste,
    TablePreviousCell, TableRedo, TableRight, TableRowEnd, TableRowStart, TableSelectAll,
    TableSelectDown, TableSelectEnd, TableSelectLeft, TableSelectPageDown, TableSelectPageUp,
    TableSelectRight, TableSelectRowEnd, TableSelectRowStart, TableSelectStart, TableSelectUp,
    TableStart, TableUndo, TableUp, TableView,
};

/// Lets action `A` move the active cell by `motion` (selecting with `extend`).
fn on_motion<A: Action>(
    base: Stateful<Div>,
    motion: Motion,
    extend: bool,
    cx: &Context<'_, TableView>,
) -> Stateful<Div> {
    base.on_action(cx.listener(move |this, _: &A, _, cx| this.move_selection(motion, extend, cx)))
}

impl Render for TableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("TableView");
        if self.shown {
            self.parse_if_needed(cx);
        }
        let family = cx.theme().mono_font_family.clone();
        if self
            .char_width
            .as_ref()
            .is_none_or(|(measured, _)| *measured != family)
            && let Some(width) = crate::workspace::hex_view::measure_char_width(window, &family)
        {
            self.char_width = Some((family.clone(), width));
        }
        let focused = self.focus.is_focused(window);
        let body = self.render_body(family, focused, cx);
        div()
            .id(("table-view", self.doc_id.raw()))
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .bg(cx.theme().background)
            .child(self.render_toolbar(cx))
            .children(self.render_find_bar(cx))
            .children(self.render_filter_bar(cx))
            .children(self.render_notice(cx))
            .child(body)
    }
}

impl TableView {
    fn render_body(
        &self,
        family: SharedString,
        focused: bool,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let base = div()
            .id(("table-grid", self.doc_id.raw()))
            .key_context(TABLE_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden();
        match &self.phase {
            Phase::Ready => self.render_grid(base, family, focused, cx),
            Phase::Failed(message) => base
                .child(
                    centered(cx)
                        .child(message.clone())
                        .child(text_button(self, cx)),
                )
                .into_any_element(),
            Phase::Idle | Phase::Parsing => base
                .child(centered(cx).child("Reading the table…"))
                .into_any_element(),
        }
    }

    fn render_grid(
        &self,
        base: Stateful<Div>,
        family: SharedString,
        focused: bool,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let char_width = self.char_width.as_ref().map_or(8.0, |(_, width)| *width);
        let columns = Columns::sized(&self.widths_for_columns(), char_width);
        let gutter = layout::gutter_width(self.table.row_count(), char_width);
        let area_width = (self.viewport[2] - gutter).max(0.0);
        let visible = columns.visible(self.scroll_x, area_width);
        let model = GridModel {
            visible: visible.clone(),
            gutter,
            scroll_x: self.scroll_x,
            top: self.top,
            names: self.header().then(|| self.header_names(visible.clone())),
            rows: self.shown_rows(visible),
            selection: self.selection,
            focused,
            found: self.found_cell(),
            family,
            columns: &columns,
        };
        let layers = self.render_layers(&model, cx);
        let measured = Rc::new(StdCell::new(self.viewport));
        let weak = cx.entity().downgrade();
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
                    let _ = weak.update(cx, |view, cx| view.set_viewport(next, cx));
                }
            })
            .into_any_element()
    }

    /// The grid's layers: cells (with the active cell and the cell editor), column header,
    /// row numbers, corner, empty-table hint, and scrollbar thumb.
    fn render_layers(&self, model: &GridModel<'_>, cx: &Context<'_, Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let empty = model.rows.is_empty().then(|| {
            div()
                .absolute()
                .top(px(HEADER_HEIGHT + 12.0))
                .left(px(model.gutter + 12.0))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(if self.rows.is_filtered() {
                    "No rows match the filter."
                } else {
                    "No rows yet. Press Enter to type the first cell."
                })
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
        let gutter_column = div()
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
        let scrollbar = self.vertical_thumb().map(|(top, height)| {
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
            gutter_column.into_any_element(),
            corner.into_any_element(),
        ];
        layers.extend(empty.map(IntoElement::into_any_element));
        layers.extend(scrollbar.map(IntoElement::into_any_element));
        layers
    }

    /// The keyboard actions of the grid.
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
            .on_action(cx.listener(|this, _: &TableClearCells, window, cx| {
                this.clear_cells(window, cx);
            }))
            .on_action(cx.listener(|this, _: &TableCopy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &TableCut, window, cx| this.cut(window, cx)))
            .on_action(cx.listener(|this, _: &TablePaste, window, cx| this.paste(window, cx)))
            .on_action(cx.listener(|this, _: &TableUndo, window, cx| this.undo(false, window, cx)))
            .on_action(cx.listener(|this, _: &TableRedo, window, cx| this.undo(true, window, cx)))
            .on_action(cx.listener(|this, _: &TableFind, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &TableEscape, _, cx| {
                if this.selection.anchor.take().is_some() || this.notice.take().is_some() {
                    cx.notify();
                }
            }))
    }

    /// The width in characters of every shown column.
    fn widths_for_columns(&self) -> Vec<usize> {
        let mut widths = self.widths.clone();
        widths.resize(self.column_count(), layout::MAX_SIZED_CHARS / 6);
        widths
    }

    fn header_names(&self, visible: std::ops::Range<usize>) -> Vec<String> {
        visible
            .map(|column| layout::cell_text(&self.table.value(&self.table_rope, 0, column)))
            .collect()
    }

    /// The rows on screen with the text of their visible cells.
    fn shown_rows(&self, visible: std::ops::Range<usize>) -> Vec<ShownRow> {
        let end = (self.top + self.visible_rows() + 1).min(self.rows.len());
        (self.top..end)
            .filter_map(|index| {
                let record = self.rows.record(index)?;
                let cells = visible
                    .clone()
                    .map(|column| {
                        layout::cell_text(&self.table.value(&self.table_rope, record, column))
                    })
                    .collect();
                Some(ShownRow {
                    index,
                    record,
                    cells,
                })
            })
            .collect()
    }

    pub(super) fn visible_rows(&self) -> usize {
        layout::visible_rows(self.viewport[3])
    }

    fn max_top(&self) -> usize {
        self.rows.len().saturating_sub(self.visible_rows())
    }

    /// Top and height of the vertical scrollbar thumb, when the rows do not all fit.
    fn vertical_thumb(&self) -> Option<(f32, f32)> {
        let total = self.rows.len();
        let visible = self.visible_rows();
        if total <= visible {
            return None;
        }
        let track = self.viewport[3] - HEADER_HEIGHT;
        #[expect(clippy::cast_precision_loss, reason = "a ratio for drawing")]
        let (share, start) = (
            visible as f32 / total as f32,
            self.top as f32 / total as f32,
        );
        let height = (track * share).max(24.0);
        Some((
            HEADER_HEIGHT + start * (track - height).max(0.0) / (1.0 - share).max(0.01),
            height,
        ))
    }

    fn set_viewport(&mut self, viewport: [f32; 4], cx: &mut Context<'_, Self>) {
        self.viewport = viewport;
        self.top = self.top.min(self.max_top());
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let delta = event.delta.pixel_delta(px(ROW_HEIGHT));
        let max = self.max_top();
        let next = layout::scrolled(
            self.top,
            -f32::from(delta.y),
            &mut self.scroll_remainder,
            max,
        );
        let scroll_x = self.clamped_scroll_x(self.scroll_x - f32::from(delta.x));
        if next != self.top || (scroll_x - self.scroll_x).abs() > f32::EPSILON {
            self.top = next;
            self.scroll_x = scroll_x;
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// The grid's content geometry: (columns, gutter width, cell area width).
    pub(super) fn geometry(&self) -> (Columns, f32, f32) {
        let char_width = self.char_width.as_ref().map_or(8.0, |(_, width)| *width);
        let columns = Columns::sized(&self.widths_for_columns(), char_width);
        let gutter = layout::gutter_width(self.table.row_count(), char_width);
        (columns, gutter, (self.viewport[2] - gutter).max(0.0))
    }

    fn clamped_scroll_x(&self, scroll_x: f32) -> f32 {
        let (columns, _, width) = self.geometry();
        scroll_x.clamp(0.0, (columns.total_width() - width).max(0.0))
    }

    /// Scrolls so the active cell is on screen.
    pub(super) fn reveal_active(&mut self) {
        let (index, column) = self.selection.active;
        self.top = layout::reveal_row(self.top, self.visible_rows(), index).min(self.max_top());
        let (columns, _, width) = self.geometry();
        self.scroll_x = self.clamped_scroll_x(columns.reveal(self.scroll_x, column, width));
    }

    /// The cell under a window position: `None` for the header row or gutter (with the
    /// column or row they name).
    fn hit(&self, position: gpui_kit::Point<Pixels>) -> Hit {
        let x = f32::from(position.x) - self.viewport[0];
        let y = f32::from(position.y) - self.viewport[1];
        let (columns, gutter, _) = self.geometry();
        let column = columns
            .at(x - gutter + self.scroll_x)
            .unwrap_or_else(|| columns.count().saturating_sub(1));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to the screen"
        )]
        let row = self.top + ((y - HEADER_HEIGHT).max(0.0) / ROW_HEIGHT) as usize;
        let row = row.min(self.rows.len().saturating_sub(1));
        match (x < gutter, y < HEADER_HEIGHT) {
            (true, true) => Hit::Corner,
            (false, true) => Hit::Column(column),
            (true, false) => Hit::Row(row),
            (false, false) => Hit::Cell((row, column)),
        }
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
        let extend = event.modifiers.shift;
        let last_row = self.rows.len().saturating_sub(1);
        let last_column = self.column_count() - 1;
        match self.hit(event.position) {
            Hit::Corner => self
                .selection
                .select_all(self.rows.len(), self.column_count()),
            Hit::Column(column) => {
                let from = if extend {
                    self.selection.anchor.unwrap_or(self.selection.active).1
                } else {
                    column
                };
                self.selection.anchor = Some((last_row, from));
                self.selection.active = (0, column);
            }
            Hit::Row(row) => {
                let from = if extend {
                    self.selection.anchor.unwrap_or(self.selection.active).0
                } else {
                    row
                };
                self.selection.anchor = Some((from, last_column));
                self.selection.active = (row, 0);
            }
            Hit::Cell(cell) => {
                self.selection.move_to(cell, extend);
                self.dragging = true;
                if event.click_count == 2 && !extend {
                    self.start_edit(None, window, cx);
                }
            }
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
        if let Hit::Cell(cell) = self.hit(event.position)
            && cell != self.selection.active
        {
            self.selection.move_to(cell, true);
            cx.notify();
        }
    }
}

/// What a click hit.
enum Hit {
    Corner,
    Column(usize),
    Row(usize),
    Cell((usize, usize)),
}

fn centered(cx: &Context<'_, TableView>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap_2()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
}
