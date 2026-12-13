//! Editing cells of a workbook tab: the cell editor, typing, clearing, the clipboard, and
//! undo. Every change goes through the session, which refuses it (with the reason shown)
//! when it could break the workbook.

use creso_core::table::{block_to_tsv, parse_clipboard};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{
    Escape, Indent, IndentInline, InputEvent, Outdent, OutdentInline, Textarea, TextareaState,
};
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement as _, KeyDownEvent, MouseButton, ParentElement as _, Styled as _, Subscription,
    Window, div, px,
};

use super::super::editing::typed_text;
use super::super::layout::{self, FONT_SIZE, ROW_HEIGHT};
use super::super::rows::GridModel;
use super::super::selection::Motion;
use super::WorkbookView;

/// Most cells one paste or clear changes.
const MAX_BLOCK_CELLS: usize = 250_000;

/// The cell being edited and its input.
pub(super) struct CellEditor {
    /// Index among the shown rows (where the input is drawn).
    index: usize,
    row: u32,
    column: u32,
    original: String,
    input: Entity<TextareaState>,
    _subscription: Subscription,
}

impl WorkbookView {
    /// Whether the input of the cell being edited has the focus.
    pub(super) fn cell_editor_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.editing.as_ref().is_some_and(|edit| {
            gpui_kit::Focusable::focus_handle(edit.input.read(cx), cx).is_focused(window)
        })
    }

    /// The sheet row shown at `index`.
    fn row_at(&self, index: usize) -> Option<u32> {
        let record = self.grid()?.rows.record(index)?;
        u32::try_from(record).ok()
    }

    /// The selected block as sheet rows (shown rows only) and columns.
    fn selected_cells(&self) -> (Vec<u32>, std::ops::Range<u32>) {
        let Some(grid) = self.grid() else {
            return (Vec::new(), 0..0);
        };
        let (rows, columns) = grid.selection.block();
        let rows = grid
            .rows
            .records(rows)
            .into_iter()
            .filter_map(|row| u32::try_from(row).ok())
            .collect();
        let start = u32::try_from(columns.start).unwrap_or(u32::MAX);
        let end = u32::try_from(columns.end).unwrap_or(u32::MAX);
        (rows, start..end)
    }

    /// Starts editing the active cell with `initial` (a typed key) or its current content.
    pub(super) fn start_edit(
        &mut self,
        initial: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.editing.is_some() {
            return;
        }
        let Some((index, column)) = self.grid().map(|grid| grid.selection.active) else {
            return;
        };
        let (Some(row), Ok(column)) = (self.row_at(index), u32::try_from(column)) else {
            return;
        };
        let Some(session) = &self.session else {
            return;
        };
        let blocker = session.read_only_reason().map(str::to_owned).or_else(|| {
            session
                .sheet(self.active)
                .and_then(|sheet| sheet.edit_blocker(row, column))
        });
        if let Some(reason) = blocker {
            self.set_notice(reason, cx);
            return;
        }
        let original = session.info(self.active, row, column).input;
        let value = initial.unwrap_or_else(|| original.clone());
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .default_value(value)
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                let current = this
                    .editing
                    .as_ref()
                    .is_some_and(|edit| &edit.input == input);
                match event {
                    InputEvent::PressEnter { shift: false, .. } if current => {
                        this.commit_edit(Some(Motion::Down), true, window, cx);
                    }
                    InputEvent::Blur if current => this.commit_edit(None, false, window, cx),
                    _ => {}
                }
            },
        );
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            let end = input.text().len();
            input.set_selected_range(end..end, cx);
        });
        if let Some(grid) = self.grid_mut() {
            grid.selection.anchor = None;
        }
        self.editing = Some(CellEditor {
            index,
            row,
            column,
            original,
            input,
            _subscription: subscription,
        });
        self.reveal_active();
        cx.notify();
    }

    /// Writes the edited value (when it changed), then moves by `motion`. `refocus` gives the
    /// focus back to the grid.
    pub(super) fn commit_edit(
        &mut self,
        motion: Option<Motion>,
        refocus: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        if refocus {
            self.focus.focus(window, cx);
        }
        if let Some(motion) = motion {
            self.move_selection(motion, false, cx);
        }
        cx.notify();
    }

    /// Writes the edited value (when it changed) without moving the focus. `false` when no
    /// cell was being edited.
    pub(super) fn finish_edit(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let Some(edit) = self.editing.take() else {
            return false;
        };
        let value = edit.input.read(cx).value().to_string();
        if value != edit.original {
            self.set_cells(&[(edit.row, edit.column, value)], cx);
        }
        true
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Sets cells from typed text as one undo step; a refusal is shown as a notice.
    pub(super) fn set_cells(
        &mut self,
        edits: &[(u32, u32, String)],
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        match session.set_cells(self.active, edits) {
            Ok(changed) => {
                if changed {
                    self.notice = None;
                    self.widen_columns(edits);
                    self.after_sheet_change(self.active);
                    self.sync_dirty(cx);
                }
                changed
            }
            Err(refused) => {
                self.set_notice(refused.0, cx);
                false
            }
        }
    }

    /// Widens columns for values that were just typed.
    fn widen_columns(&mut self, edits: &[(u32, u32, String)]) {
        let Some(grid) = self.grid_mut() else {
            return;
        };
        for (_, column, value) in edits {
            let column = *column as usize;
            let chars = layout::cell_text(value)
                .chars()
                .count()
                .min(layout::MAX_SIZED_CHARS);
            if grid.widths.len() <= column {
                grid.widths.resize(column + 1, layout::MAX_SIZED_CHARS / 6);
            }
            if let Some(width) = grid.widths.get_mut(column) {
                *width = (*width).max(chars);
            }
        }
    }

    /// Typing a character on the grid starts editing the active cell with it.
    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.editing.is_some() {
            return;
        }
        let Some(text) = typed_text(event) else {
            return;
        };
        cx.stop_propagation();
        self.start_edit(Some(text.to_owned()), window, cx);
    }

    pub(super) fn move_selection(
        &mut self,
        motion: Motion,
        extend: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.editing.is_some() {
            return;
        }
        let page = self.visible_rows().saturating_sub(1);
        let columns = self.column_total();
        if let Some(grid) = self.grid_mut() {
            let rows = grid.rows.len().max(1);
            grid.selection.apply(motion, extend, rows, columns, page);
        }
        self.reveal_active();
        cx.notify();
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let columns = self.column_total();
        if let Some(grid) = self.grid_mut() {
            grid.selection.select_all(grid.rows.len().max(1), columns);
            cx.notify();
        }
    }

    /// Copies the selected cells as tab-separated text, as they are shown.
    pub(super) fn copy(&self, cx: &Context<'_, Self>) {
        let Some(session) = self.session.as_ref().filter(|_| self.editing.is_none()) else {
            return;
        };
        let (rows, columns) = self.selected_cells();
        if rows.len().saturating_mul(columns.len()) > MAX_BLOCK_CELLS {
            return;
        }
        let block: Vec<Vec<String>> = rows
            .iter()
            .map(|&row| {
                columns
                    .clone()
                    .map(|column| {
                        session
                            .display(self.active, row, column)
                            .map_or_else(String::new, |shown| shown.text)
                    })
                    .collect()
            })
            .collect();
        if !block.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(block_to_tsv(&block)));
        }
    }

    pub(super) fn cut(&mut self, cx: &mut Context<'_, Self>) {
        if self.editing.is_none() {
            self.copy(cx);
            self.clear_cells(cx);
        }
    }

    /// Empties the selected cells that have content (formats stay).
    pub(super) fn clear_cells(&mut self, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let (rows, columns) = self.selected_cells();
        let Some(sheet) = self.sheet() else {
            return;
        };
        let edits: Vec<(u32, u32, String)> = rows
            .iter()
            .flat_map(|&row| columns.clone().map(move |column| (row, column)))
            .filter(|&(row, column)| sheet.cell(row, column).is_some())
            .take(MAX_BLOCK_CELLS + 1)
            .map(|(row, column)| (row, column, String::new()))
            .collect();
        if edits.len() > MAX_BLOCK_CELLS {
            self.set_notice(
                "Select fewer cells to clear (at most 250,000 at a time).",
                cx,
            );
            return;
        }
        self.set_cells(&edits, cx);
    }

    /// Pastes tab-separated text at the active cell; one value fills the selection.
    pub(super) fn paste(&mut self, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let block = parse_clipboard(&text);
        let (rows, columns) = self.selected_cells();
        let single = block.len() == 1 && block.first().is_some_and(|values| values.len() == 1);
        let area = if single {
            rows.len().saturating_mul(columns.len())
        } else {
            block.iter().map(Vec::len).sum()
        };
        if area > MAX_BLOCK_CELLS {
            self.set_notice("Too many cells to paste at once (at most 250,000).", cx);
            return;
        }
        let mut edits = Vec::new();
        if let [[single]] = block
            .iter()
            .map(Vec::as_slice)
            .collect::<Vec<_>>()
            .as_slice()
        {
            for &row in &rows {
                edits.extend(
                    columns
                        .clone()
                        .map(|column| (row, column, (*single).clone())),
                );
            }
        } else {
            let Some((start, column)) = self.grid().map(|grid| grid.selection.active) else {
                return;
            };
            let Ok(left) = u32::try_from(column) else {
                return;
            };
            for (offset, values) in block.iter().enumerate() {
                let Some(row) = self.row_at(start + offset) else {
                    break;
                };
                for (column, value) in (left..).zip(values) {
                    edits.push((row, column, value.clone()));
                }
            }
        }
        self.set_cells(&edits, cx);
    }

    /// Undoes (or redoes) the last change of the workbook and shows the sheet it changed.
    pub(crate) fn undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let changed = if redo { session.redo() } else { session.undo() };
        let Some(sheet) = changed else {
            return;
        };
        if sheet != self.active {
            self.show_sheet(sheet, window, cx);
        }
        self.after_sheet_change(sheet);
        // Rows may have moved: the filter runs again on the changed sheet.
        if let Some(query) = self
            .grid()
            .filter(|grid| !grid.filter.is_empty())
            .map(|grid| grid.filter.clone())
        {
            self.set_filter(query, cx);
        }
        self.sync_dirty(cx);
        cx.notify();
    }

    /// The input over the cell being edited (it grows downward for longer values).
    pub(super) fn render_cell_editor(
        &self,
        model: &GridModel<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        let edit = self.editing.as_ref()?;
        let column = edit.column as usize;
        let (x, y) = model.cell_origin(edit.index, column)?;
        let width = model.columns.width(column).max(180.0);
        let theme = cx.theme();
        Some(
            div()
                .id(("workbook-cell-editor", self.doc_id.raw()))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .min_h(px(ROW_HEIGHT))
                .bg(theme.background)
                .border_2()
                .border_color(theme.primary)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.cancel_edit(window, cx);
                }))
                // The app binds `escape` to `DismissModal`, which wins over the input's own
                // `Escape`.
                .capture_action(cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                    cx.stop_propagation();
                    this.cancel_edit(window, cx);
                }))
                .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Right), true, window, cx);
                }))
                .capture_action(cx.listener(|this, _: &Indent, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Right), true, window, cx);
                }))
                .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Left), true, window, cx);
                }))
                .capture_action(cx.listener(|this, _: &Outdent, window, cx| {
                    cx.stop_propagation();
                    this.commit_edit(Some(Motion::Left), true, window, cx);
                }))
                .child(
                    Textarea::new(&edit.input)
                        .bordered(false)
                        .text_size(px(FONT_SIZE))
                        .font_family(model.family.clone()),
                )
                .into_any_element(),
        )
    }
}
