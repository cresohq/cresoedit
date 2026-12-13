//! Toolbar commands of a workbook tab: formatting, sorting, inserting and adding rows, and the
//! row filter. Sorting and inserting first check off the UI thread whether formulas on other
//! sheets could refer to the rows; the filter also runs there.

use std::sync::Arc;
use std::time::Duration;

use creso_workbook::LookToggle;
use gpui_kit::Context;

use super::super::layout;
use super::super::selection::ShownRows;
use super::WorkbookView;

/// Pause after typing in the filter before the rows are filtered.
const FILTER_DELAY: Duration = Duration::from_millis(150);
/// Rows and columns read to size the columns of a sheet when it loads.
const SAMPLED_ROWS: u32 = 200;
const SAMPLED_COLUMNS: u32 = 1_000;
/// Narrowest column, in characters.
const MIN_CHARS: usize = 6;

/// A change that moves rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowMove {
    Sort { descending: bool },
    InsertAbove,
}

impl WorkbookView {
    /// Turns bold, italic, or underline on or off for the selected cells.
    pub(super) fn toggle_look(&mut self, toggle: LookToggle, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let Some(grid) = self.grid() else {
            return;
        };
        if grid.rows.is_filtered() {
            self.set_notice("Clear the filter to format a block of cells.", cx);
            return;
        }
        let (rows, columns) = grid.selection.block();
        let to_u32 = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
        let rows = to_u32(rows.start)..=to_u32(rows.end.saturating_sub(1));
        let columns = to_u32(columns.start)..=to_u32(columns.end.saturating_sub(1));
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.toggle_look(self.active, rows, columns, toggle) {
            Ok(()) => {
                self.notice = None;
                self.after_sheet_change(self.active);
                self.sync_dirty(cx);
            }
            Err(refused) => self.notice = Some(refused.0.into()),
        }
        cx.notify();
    }

    /// Whether the active cell has `toggle` on (for the toolbar buttons).
    pub(super) fn active_look(&self, toggle: LookToggle) -> bool {
        let Some((session, grid)) = self.session.as_ref().zip(self.grid()) else {
            return false;
        };
        let (index, column) = grid.selection.active;
        let shown = grid
            .rows
            .record(index)
            .and_then(|row| Some((u32::try_from(row).ok()?, u32::try_from(column).ok()?)))
            .and_then(|(row, column)| session.display(self.active, row, column));
        shown.is_some_and(|shown| match toggle {
            LookToggle::Bold => shown.look.bold,
            LookToggle::Italic => shown.look.italic,
            LookToggle::Underline => shown.look.underline,
        })
    }

    /// Sorts or inserts a row once formulas on other sheets are known not to refer to it.
    pub(super) fn move_rows(&mut self, change: RowMove, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() || self.row_move.is_some() {
            return;
        }
        if self.grid().is_some_and(|grid| grid.rows.is_filtered()) {
            self.set_notice("Clear the filter before sorting or inserting rows.", cx);
            return;
        }
        let Some(check) = self
            .session
            .as_ref()
            .map(|session| session.formula_check(self.active))
        else {
            return;
        };
        let sheet = self.active;
        self.row_move = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { check.run() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.row_move = None;
                match result {
                    Ok(other_formulas) if view.active == sheet => {
                        view.apply_row_move(change, other_formulas, cx);
                    }
                    Ok(_) => {}
                    Err(error) => view.set_notice(error.to_string(), cx),
                }
            });
        }));
    }

    fn apply_row_move(
        &mut self,
        change: RowMove,
        other_formulas: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(grid) = self.grid() else {
            return;
        };
        let (rows, _) = grid.selection.block();
        let (active_row, column) = grid.selection.active;
        let last = self
            .sheet()
            .map_or(0, |sheet| sheet.row_count().saturating_sub(1));
        let to_u32 = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let result = match change {
            RowMove::Sort { descending } => {
                // A block of rows sorts on its own; otherwise every row below the first.
                let range = if rows.len() > 1 {
                    to_u32(rows.start)..=to_u32(rows.end - 1)
                } else {
                    1..=last.max(1)
                };
                session
                    .sort_rows(
                        self.active,
                        range,
                        to_u32(column),
                        descending,
                        other_formulas,
                    )
                    .map(|()| true)
            }
            RowMove::InsertAbove => {
                session.insert_row(self.active, to_u32(active_row), other_formulas)
            }
        };
        match result {
            Ok(moved) => {
                self.notice = None;
                if !moved && change == RowMove::InsertAbove {
                    self.add_row(cx);
                    return;
                }
                self.after_sheet_change(self.active);
                self.sync_dirty(cx);
            }
            Err(refused) => self.notice = Some(refused.0.into()),
        }
        cx.notify();
    }

    /// Adds an empty row below the last one and selects it.
    pub(super) fn add_row(&mut self, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        if self.grid().is_some_and(|grid| grid.rows.is_filtered()) {
            self.set_notice("Clear the filter to add rows.", cx);
            return;
        }
        if let Some(grid) = self.grid_mut() {
            grid.extra_rows += 1;
        }
        self.after_sheet_change(self.active);
        if let Some(grid) = self.grid_mut() {
            let column = grid.selection.active.1;
            grid.selection
                .move_to((grid.rows.len().saturating_sub(1), column), false);
        }
        self.reveal_active();
        cx.notify();
    }

    /// Filters the rows of the active sheet by the text in the filter bar.
    pub(super) fn set_filter(&mut self, query: String, cx: &mut Context<'_, Self>) {
        let sheet = self.active;
        let Some(grid) = self.grid_mut() else {
            return;
        };
        grid.filter = query;
        if grid.filter.is_empty() {
            grid.filter_task = None;
            grid.rows = ShownRows::default();
            self.after_sheet_change(sheet);
            cx.notify();
            return;
        }
        let Some(reader) = self
            .session
            .as_ref()
            .and_then(|session| session.reader(sheet))
        else {
            return;
        };
        let query = self
            .grid()
            .map_or_else(String::new, |grid| grid.filter.clone());
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FILTER_DELAY).await;
            let filter = query.clone();
            let rows = cx
                .background_executor()
                .spawn(async move { reader.filter_rows(&filter) })
                .await;
            let _ = this.update(cx, |view, cx| {
                let Some(grid) = view.grids.get_mut(sheet).and_then(Option::as_mut) else {
                    return;
                };
                if grid.filter != query {
                    return;
                }
                grid.filter_task = None;
                let rows: Arc<[usize]> = rows.into_iter().map(|row| row as usize).collect();
                grid.rows = ShownRows::Filtered(rows);
                grid.top = 0;
                grid.selection = super::super::selection::Selection::default();
                cx.notify();
            });
        });
        if let Some(grid) = self.grid_mut() {
            grid.filter_task = Some(task);
        }
    }

    /// Characters each column of sheet `index` is sized for, from its first rows.
    pub(super) fn sample_widths(&self, index: usize) -> Vec<usize> {
        let Some(sheet) = self
            .session
            .as_ref()
            .and_then(|session| session.sheet(index))
        else {
            return Vec::new();
        };
        let columns = sheet.column_count().min(SAMPLED_COLUMNS);
        let rows = sheet.row_count().min(SAMPLED_ROWS);
        let mut widths = vec![MIN_CHARS; columns as usize];
        let Some(session) = &self.session else {
            return widths;
        };
        for row in 0..rows {
            for (column, width) in (0..columns).zip(widths.iter_mut()) {
                if let Some(shown) = session.display(index, row, column) {
                    *width = (*width).max(shown.text.chars().count().min(layout::MAX_SIZED_CHARS));
                }
            }
        }
        widths
    }
}
