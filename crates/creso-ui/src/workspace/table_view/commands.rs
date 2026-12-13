//! Grid commands: clipboard, clearing, undo and redo, rows and columns, and sorting.

use std::sync::Arc;

use creso_core::table::{
    CellChanges, SortOrder, block_to_tsv, delete_columns, delete_rows, insert_column, insert_rows,
    parse_clipboard, sort_permutation, sort_rows,
};
use gpui_kit::{ClipboardItem, Context, Window};

use super::TableView;

impl TableView {
    /// The records of the selected rows (shown rows only: a filter's hidden rows stay).
    fn selected_records(&self) -> Vec<usize> {
        let (rows, _) = self.selection.block();
        self.rows.records(rows)
    }

    /// Copies the selected cells as tab-separated text.
    pub(super) fn copy(&self, cx: &Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let (_, columns) = self.selection.block();
        let block: Vec<Vec<String>> = self
            .selected_records()
            .into_iter()
            .map(|record| {
                columns
                    .clone()
                    .map(|column| self.table.value(&self.table_rope, record, column))
                    .collect()
            })
            .collect();
        if !block.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(block_to_tsv(&block)));
        }
    }

    pub(super) fn cut(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_none() {
            self.copy(cx);
            self.clear_cells(window, cx);
        }
    }

    /// Empties the selected cells (cells a short row does not have stay missing).
    pub(super) fn clear_cells(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let (_, columns) = self.selection.block();
        let mut changes = CellChanges::new();
        for record in self.selected_records() {
            let cells = self
                .table
                .record(record)
                .map_or(0, |record| record.cells().len());
            let row = changes.entry(record).or_default();
            for column in columns.clone().filter(|&column| column < cells) {
                row.insert(column, String::new());
            }
        }
        self.set_values(&changes, window, cx);
    }

    /// Pastes tab-separated clipboard text at the active cell. A single value fills every
    /// selected cell.
    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let block = parse_clipboard(&text);
        let (rows, columns) = self.selection.block();
        let single = match block.as_slice() {
            [row] => match row.as_slice() {
                [value] if self.selection.anchor.is_some() => Some(value.clone()),
                _ => None,
            },
            _ => None,
        };
        let mut changes = CellChanges::new();
        if let Some(value) = single {
            for record in self.rows.records(rows) {
                let row = changes.entry(record).or_default();
                for column in columns.clone() {
                    row.insert(column, value.clone());
                }
            }
        } else {
            let (top, left) = (rows.start, columns.start);
            for (offset, values) in block.iter().enumerate() {
                let Some(record) = self.record_at(top + offset) else {
                    self.set_notice("Clear the filter to paste below the last shown row.", cx);
                    return;
                };
                let row = changes.entry(record).or_default();
                for (column, value) in values.iter().enumerate() {
                    row.insert(left + column, value.clone());
                }
            }
            let width = block.iter().map(Vec::len).max().unwrap_or(1).max(1);
            self.selection.anchor = Some((top, left));
            self.selection.active = (top + block.len().saturating_sub(1), left + width - 1);
        }
        self.set_values(&changes, window, cx);
        cx.notify();
    }

    /// Undoes (or redoes) the last change of the tab's text, whether it was made in the grid
    /// or in the text editor.
    pub(super) fn undo(&self, redo: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        self.editor.update(cx, |editor, cx| {
            if redo {
                editor.redo_edit(window, cx);
            } else {
                editor.undo_edit(window, cx);
            }
        });
    }

    /// Inserts an empty row below the active one.
    pub(super) fn insert_row(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let (index, column) = self.selection.active;
        let at = self.rows.record(index).map_or_else(
            || self.table.row_count().max(self.first_row()),
            |record| record + 1,
        );
        let edits = insert_rows(&self.table, &self.table_rope, at, 1);
        if self.apply(edits, window, cx) && !self.rows.is_filtered() {
            let next = if self.rows.len() == 0 { 0 } else { index + 1 };
            self.selection.move_to((next, column), false);
        }
    }

    pub(super) fn delete_selected_rows(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let records = self.selected_records();
        let edits = delete_rows(&self.table, &self.table_rope, &records);
        if self.apply(edits, window, cx) {
            self.selection.anchor = None;
        }
    }

    /// Inserts an empty column right of the active one.
    pub(super) fn insert_column_right(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let (index, column) = self.selection.active;
        let at = (column + 1).min(self.table.column_count());
        let edits = insert_column(&self.table, &self.table_rope, at);
        if self.apply(edits, window, cx) {
            self.widths.insert(at.min(self.widths.len()), 6);
            self.selection.move_to((index, at), false);
        }
    }

    pub(super) fn delete_selected_columns(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (_, columns) = self.selection.block();
        let edits = delete_columns(&self.table, &self.table_rope, columns.clone());
        if self.apply(edits, window, cx) {
            let end = columns.end.min(self.widths.len());
            self.widths.drain(columns.start.min(end)..end);
            self.selection.anchor = None;
        }
    }

    /// Sorts every data row (hidden ones too) by the active column, as one undo step. The
    /// order is worked out off the UI thread.
    pub(super) fn sort(&mut self, order: SortOrder, window: &Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() || !self.can_edit(cx) {
            return;
        }
        let column = self.selection.active.1;
        let first = self.first_row();
        let table = Arc::clone(&self.table);
        let rope = self.table_rope.clone();
        let generation = self.generation;
        self.set_notice("Sorting…", cx);
        cx.spawn_in(window, async move |this, cx| {
            let edit = cx
                .background_executor()
                .spawn(async move {
                    let permutation = sort_permutation(&table, &rope, column, order, first);
                    let sorted = permutation.iter().copied().eq(first..table.row_count());
                    (sort_rows(&table, &rope, &permutation, first), sorted)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.notice = None;
                match edit {
                    _ if view.generation != generation => {
                        view.set_notice("The table changed while sorting. Sort again.", cx);
                    }
                    (Some(edit), _) => {
                        view.apply(vec![edit], window, cx);
                    }
                    (None, true) => view.set_notice("The rows are already in this order.", cx),
                    (None, false) => view.set_notice(
                        "The rows cannot be sorted: the last row has a quote that is never closed.",
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
