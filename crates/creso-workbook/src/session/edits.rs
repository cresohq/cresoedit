//! Edits: typing values, formatting, sorting, and inserting rows. Each is one undo step and
//! is refused as a whole, with the reason, when it could break the workbook.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::input::{self, Typed};
use super::{CellChange, Op, Session};
use crate::Refused;
use crate::model::{Cell, Formula, FormulaKind, Row, Value};
use crate::numfmt::NumberKind;
use crate::styles::StyleKey;

/// Most cells one formatting edit changes.
const MAX_FORMAT_CELLS: u64 = 250_000;
/// Built-in number formats for typed dates.
const DATE_FORMAT: u32 = 14;
const DATE_TIME_FORMAT: u32 = 22;

/// Which font property a formatting edit toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookToggle {
    Bold,
    Italic,
    Underline,
}

impl Session {
    /// Why sheet `sheet` cannot be edited at all, if it cannot.
    fn sheet_blocker(&self, sheet: usize) -> Result<&crate::Sheet, Refused> {
        if let Some(reason) = self.read_only_reason() {
            return Err(Refused::new(reason));
        }
        let loaded = self
            .sheet(sheet)
            .ok_or_else(|| Refused::new("The sheet is still loading. Try again in a moment."))?;
        if let Some(reason) = loaded.read_only_reason() {
            return Err(Refused::new(reason));
        }
        Ok(loaded)
    }

    /// Sets cells from typed text (`=…` formulas, `'…` literal text, values) as one undo
    /// step. Returns whether anything changed.
    ///
    /// # Errors
    /// [`Refused`] when the sheet is read-only or a cell cannot be edited; nothing changes.
    pub fn set_cells(
        &mut self,
        sheet: usize,
        edits: &[(u32, u32, String)],
    ) -> Result<bool, Refused> {
        let target = self.sheet_blocker(sheet)?;
        for (row, column, _) in edits {
            if let Some(reason) = target.edit_blocker(*row, *column) {
                return Err(Refused(reason));
            }
        }
        let date1904 = self.book.date1904();
        let mut changes = Vec::new();
        let mut planned = Vec::new();
        for (row, column, text) in edits {
            let before = target.cell(*row, *column).cloned();
            let style = before.as_ref().map_or(0, Cell::style);
            let (kind, _) = self.kind_and_font(style);
            planned.push((
                *row,
                *column,
                before,
                style,
                input::parse(text, kind, date1904),
                kind,
            ));
        }
        // Styles derived for an edit that is refused or changes nothing are dropped again.
        let styles = self.styles.clone();
        for (row, column, before, style, typed, kind) in planned {
            let after = match self.typed_cell(typed, style, kind) {
                Ok(after) => after,
                Err(refused) => {
                    self.styles = styles;
                    return Err(refused);
                }
            };
            if same_content(before.as_ref(), after.as_ref()) {
                continue;
            }
            changes.push(CellChange {
                row,
                column,
                before,
                after,
            });
        }
        if changes.is_empty() {
            self.styles = styles;
            return Ok(false);
        }
        self.values_changed = true;
        self.push(Op::Cells {
            sheet,
            changes,
            values: true,
        });
        Ok(true)
    }

    /// The cell typed text makes (keeping the cell's format; dates get a date format).
    fn typed_cell(
        &mut self,
        typed: Typed,
        style: u32,
        kind: NumberKind,
    ) -> Result<Option<Cell>, Refused> {
        let cell = |value| Some(Cell::edited(value, None, style));
        Ok(match typed {
            Typed::Empty if style == 0 => None,
            Typed::Empty => cell(Value::Empty),
            Typed::Formula(text) => Some(Cell::edited(
                Value::Empty,
                Some(Formula {
                    text: Arc::from(text),
                    kind: FormulaKind::Normal,
                }),
                style,
            )),
            Typed::Text(text) => cell(Value::Text(Arc::from(text))),
            Typed::Number(number) => cell(Value::Number(number)),
            Typed::Bool(value) => cell(Value::Bool(value)),
            Typed::Date(serial, time) => {
                let style = if kind.is_date() {
                    style
                } else {
                    let key = StyleKey {
                        base: style,
                        look: None,
                        num_fmt: Some(if time { DATE_TIME_FORMAT } else { DATE_FORMAT }),
                    };
                    self.book.styles.derive(&mut self.styles, key)?
                };
                Some(Cell::edited(Value::Number(serial), None, style))
            }
        })
    }

    /// Turns bold, italic, or underline on for every cell of the block (off when all of them
    /// have it already), as one undo step.
    ///
    /// # Errors
    /// [`Refused`] for read-only sheets, workbooks without a style table, or blocks larger
    /// than 250,000 cells.
    pub fn toggle_look(
        &mut self,
        sheet: usize,
        rows: std::ops::RangeInclusive<u32>,
        columns: std::ops::RangeInclusive<u32>,
        toggle: LookToggle,
    ) -> Result<(), Refused> {
        let target = self.sheet_blocker(sheet)?;
        let area = (u64::from(*rows.end()) + 1).saturating_sub(u64::from(*rows.start()))
            * (u64::from(*columns.end()) + 1).saturating_sub(u64::from(*columns.start()));
        if area > MAX_FORMAT_CELLS {
            return Err(Refused::new(
                "Select fewer cells to format (at most 250,000 at a time).",
            ));
        }
        let mut cells = Vec::new();
        for row in rows {
            for column in columns.clone() {
                cells.push((row, column, target.cell(row, column).cloned()));
            }
        }
        let get = |look: crate::FontLook| match toggle {
            LookToggle::Bold => look.bold,
            LookToggle::Italic => look.italic,
            LookToggle::Underline => look.underline,
        };
        let turn_on = cells
            .iter()
            .any(|(_, _, cell)| !get(self.kind_and_font(cell.as_ref().map_or(0, Cell::style)).1));
        let mut changes = Vec::new();
        let styles = self.styles.clone();
        for (row, column, before) in cells {
            let style = before.as_ref().map_or(0, Cell::style);
            let mut look = self.kind_and_font(style).1;
            if get(look) == turn_on {
                continue;
            }
            match toggle {
                LookToggle::Bold => look.bold = turn_on,
                LookToggle::Italic => look.italic = turn_on,
                LookToggle::Underline => look.underline = turn_on,
            }
            let key = StyleKey {
                base: style,
                look: Some(look),
                num_fmt: None,
            };
            let new_style = match self.book.styles.derive(&mut self.styles, key) {
                Ok(new_style) => new_style,
                Err(refused) => {
                    self.styles = styles;
                    return Err(refused);
                }
            };
            let after = before.as_ref().map_or_else(
                || Cell::edited(Value::Empty, None, new_style),
                |cell| Cell {
                    style: new_style,
                    ..cell.clone()
                },
            );
            changes.push(CellChange {
                row,
                column,
                before,
                after: Some(after),
            });
        }
        if !changes.is_empty() {
            self.push(Op::Cells {
                sheet,
                changes,
                values: false,
            });
        }
        Ok(())
    }

    /// Why rows of `sheet` cannot be moved. `other_formulas` says whether other sheets have
    /// formulas (see [`crate::FormulaCheck`]).
    fn row_move_blocker(
        &self,
        sheet: usize,
        other_formulas: bool,
    ) -> Result<&crate::Sheet, Refused> {
        let target = self.sheet_blocker(sheet)?;
        if let Some(reason) = self
            .book
            .row_move_blocker()
            .or_else(|| target.row_move_blocker())
        {
            return Err(Refused(reason));
        }
        if other_formulas {
            return Err(Refused::new(
                "Formulas on other sheets could refer to these rows. Sort or insert rows in Excel.",
            ));
        }
        Ok(target)
    }

    /// Sorts rows `rows` of `sheet` by `column` (empty cells last) as one undo step.
    ///
    /// # Errors
    /// [`Refused`] when moving rows could break references (see the message).
    pub fn sort_rows(
        &mut self,
        sheet: usize,
        rows: std::ops::RangeInclusive<u32>,
        column: u32,
        descending: bool,
        other_formulas: bool,
    ) -> Result<(), Refused> {
        let target = self.row_move_blocker(sheet, other_formulas)?;
        let before = target.rows.clone();
        let mut after: BTreeMap<u32, Row> = BTreeMap::new();
        let mut keyed = Vec::new();
        let mut blank = Vec::new();
        for (index, row) in &before {
            if rows.contains(index) {
                match row.cells.get(&column).map(|cell| &cell.value) {
                    None | Some(Value::Empty) => blank.push(row.clone()),
                    Some(value) => keyed.push((value.clone(), row.clone())),
                }
            } else {
                after.insert(*index, row.clone());
            }
        }
        keyed.sort_by(|(a, _), (b, _)| {
            let order = compare(a, b);
            if descending { order.reverse() } else { order }
        });
        let sorted = keyed.into_iter().map(|(_, row)| row).chain(blank);
        after.extend((*rows.start()..).zip(sorted));
        if after == before {
            return Ok(());
        }
        self.push(Op::Rows {
            sheet,
            before,
            after,
        });
        Ok(())
    }

    /// Inserts an empty row above row `at`, moving the rows below down, as one undo step.
    /// Returns `false` when no row is below `at` (nothing moves, nothing to record).
    ///
    /// # Errors
    /// [`Refused`] when moving rows could break references.
    pub fn insert_row(
        &mut self,
        sheet: usize,
        at: u32,
        other_formulas: bool,
    ) -> Result<bool, Refused> {
        let loaded = self.sheet_blocker(sheet)?;
        if loaded.rows.range(at..).next().is_none() {
            return Ok(false);
        }
        if loaded.row_count() > crate::cellref::MAX_ROW {
            return Err(Refused::new("The sheet already uses its last row."));
        }
        let target = self.row_move_blocker(sheet, other_formulas)?;
        let before = target.rows.clone();
        let after = before
            .iter()
            .map(|(index, row)| {
                let index = if *index >= at { index + 1 } else { *index };
                (index, row.clone())
            })
            .collect();
        self.push(Op::Rows {
            sheet,
            before,
            after,
        });
        Ok(true)
    }
}

/// Whether two cells hold the same content and format (where they came from aside).
fn same_content(a: Option<&Cell>, b: Option<&Cell>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.value == b.value && a.formula == b.formula && a.style == b.style,
        (Some(cell), None) | (None, Some(cell)) => {
            cell.value == Value::Empty && cell.formula.is_none() && cell.style == 0
        }
    }
}

/// Sort order of values: numbers, then text (ignoring case), then booleans, then errors.
fn compare(a: &Value, b: &Value) -> Ordering {
    let rank = |value: &Value| match value {
        Value::Number(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
        Value::Empty => 4,
    };
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
        (Value::Text(a), Value::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        _ => rank(a).cmp(&rank(b)),
    }
}
