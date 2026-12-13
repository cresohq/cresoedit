//! An open workbook with its loaded sheets, edits, undo and redo history, and saving.

mod edits;
mod input;
mod query;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use crate::model::{Cell, FormulaKind, Row, Sheet, Value};
use crate::numfmt::{NumberKind, format_number};
use crate::styles::StyleEdits;
use crate::{Refused, Workbook, WorkbookError, write};

pub use edits::LookToggle;
pub use query::{FormulaCheck, SheetReader};

/// How a cell looks in the grid.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent display flags of one cell"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// The cell has a formula (its cached result is shown).
    pub formula: bool,
    /// The formula's cached result may be out of date.
    pub stale: bool,
    /// A number, date, or boolean (aligned right).
    pub number: bool,
    pub error: bool,
}

/// A cell as the grid shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CellDisplay {
    pub text: String,
    pub look: Look,
}

/// A cell as the formula bar and cell editor show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CellInfo {
    /// The text that, typed again, gives the same cell: `=formula`, `'text` for text that
    /// would otherwise be read as something else, or the value.
    pub input: String,
    /// A note about the cell (shared formula, stale result).
    pub note: Option<&'static str>,
}

/// One undoable change.
#[derive(Debug, Clone)]
enum Op {
    Cells {
        sheet: usize,
        changes: Vec<CellChange>,
        /// Values changed, not only formatting.
        values: bool,
    },
    Rows {
        sheet: usize,
        before: BTreeMap<u32, Row>,
        after: BTreeMap<u32, Row>,
    },
}

#[derive(Debug, Clone)]
struct CellChange {
    row: u32,
    column: u32,
    before: Option<Cell>,
    after: Option<Cell>,
}

/// Where a save goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveTarget {
    /// Replace the open file. Without `overwrite`, fails with [`WorkbookError::Conflict`] when
    /// another program changed it.
    InPlace { overwrite: bool },
    /// Write to another file. Without `overwrite` (a name the dialog did not confirm), fails
    /// with [`WorkbookError::Exists`] when the file is already there.
    SaveAs { path: PathBuf, overwrite: bool },
}

/// A finished save.
#[derive(Debug, Clone)]
pub struct Saved {
    pub path: PathBuf,
    /// Size and modification time of the written file.
    pub stamp: Option<(u64, SystemTime)>,
    position: usize,
    /// The written file asks Excel to recalculate formulas when it opens.
    recalc: bool,
}

/// Everything a save needs, taken from the session so it can run off the UI thread.
#[derive(Debug, Clone)]
pub struct SaveJob {
    book: Arc<Workbook>,
    sheets: Vec<Option<Arc<Sheet>>>,
    styles: StyleEdits,
    values_changed: bool,
    path: PathBuf,
    stamp: Option<(u64, SystemTime)>,
    position: usize,
}

/// An open workbook and its edits.
#[derive(Debug, Clone)]
pub struct Session {
    book: Arc<Workbook>,
    sheets: Vec<Option<Arc<Sheet>>>,
    styles: StyleEdits,
    history: Vec<Op>,
    /// Ops before this index are applied.
    position: usize,
    /// The history position the file on disk matches (`None` when it cannot be reached).
    saved: Option<usize>,
    /// A value changed since the workbook opened, so cached formula results may be stale.
    values_changed: bool,
    /// The file on disk was saved here asking Excel to recalculate, so its cached formula
    /// results are those of the values Excel last saw.
    saved_recalc: bool,
    path: PathBuf,
    stamp: Option<(u64, SystemTime)>,
}

impl Session {
    pub fn new(book: Workbook) -> Self {
        let count = book.sheets().len();
        Self {
            path: book.path().to_path_buf(),
            stamp: book.stamp,
            book: Arc::new(book),
            sheets: vec![None; count],
            styles: StyleEdits::default(),
            history: Vec::new(),
            position: 0,
            saved: Some(0),
            values_changed: false,
            saved_recalc: false,
        }
    }

    pub const fn book(&self) -> &Arc<Workbook> {
        &self.book
    }

    /// The file the session saves to.
    pub const fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn sheet(&self, index: usize) -> Option<&Sheet> {
        self.sheets.get(index)?.as_deref()
    }

    /// Stores a sheet loaded with [`Workbook::load_sheet`] (ignored if already loaded).
    pub fn insert_sheet(&mut self, index: usize, sheet: Sheet) {
        if let Some(slot) = self.sheets.get_mut(index).filter(|slot| slot.is_none()) {
            *slot = Some(Arc::new(sheet));
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.position)
    }

    /// Number of applied undo steps. One input can push, undo or redo a step.
    pub const fn history_position(&self) -> usize {
        self.position
    }

    /// Reconstruct a confirmed save during recovery without writing the workbook.
    /// Only the latest verified save supplies the file to check for future conflicts.
    pub fn note_save_boundary(&mut self, path: Option<PathBuf>) {
        self.saved = Some(self.position);
        self.saved_recalc |= self.values_changed;
        if let Some(path) = path {
            self.stamp = crate::stamp(&path);
            self.path = path;
        }
    }

    pub const fn can_undo(&self) -> bool {
        self.position > 0
    }

    pub const fn can_redo(&self) -> bool {
        self.position < self.history.len()
    }

    /// Whether formula results shown may be out of date.
    pub fn results_may_be_stale(&self) -> bool {
        self.book.recalc_pending() || self.saved_recalc || self.has_unsaved_value_edits()
    }

    /// Whether values differ from the file on disk (formatting aside): the shown formula
    /// results then no longer match even the file's own cached results.
    pub fn has_unsaved_value_edits(&self) -> bool {
        let Some(saved) = self.saved else {
            return self.values_changed;
        };
        let range = saved.min(self.position)..saved.max(self.position);
        self.history.get(range).is_some_and(|ops| {
            ops.iter()
                .any(|op| matches!(op, Op::Cells { values: true, .. }))
        })
    }

    /// Why the workbook cannot be saved, if it cannot.
    pub fn read_only_reason(&self) -> Option<&str> {
        self.book.read_only_reason()
    }

    fn kind_and_font(&self, style: u32) -> (NumberKind, crate::FontLook) {
        self.book.styles.look(&self.styles, style)
    }

    /// Cell (`row`, `column`) of sheet `sheet` as the grid shows it.
    pub fn display(&self, sheet: usize, row: u32, column: u32) -> Option<CellDisplay> {
        let cell = self.sheet(sheet)?.cell(row, column)?;
        Some(query::display_cell(
            &self.book,
            &self.styles,
            self.results_may_be_stale(),
            cell,
        ))
    }

    /// The check whether other sheets have formulas, needed before rows of `sheet` move.
    pub fn formula_check(&self, sheet: usize) -> FormulaCheck {
        FormulaCheck {
            book: Arc::clone(&self.book),
            sheets: self.sheets.clone(),
            sheet,
        }
    }

    /// A snapshot of sheet `sheet` for reading off the UI thread (filtering).
    pub fn reader(&self, sheet: usize) -> Option<SheetReader> {
        Some(SheetReader {
            book: Arc::clone(&self.book),
            sheet: Arc::clone(self.sheets.get(sheet)?.as_ref()?),
            styles: self.styles.clone(),
            stale: self.results_may_be_stale(),
        })
    }

    /// Cell (`row`, `column`) as the formula bar and the cell editor show it.
    pub fn info(&self, sheet: usize, row: u32, column: u32) -> CellInfo {
        let Some(cell) = self.sheet(sheet).and_then(|sheet| sheet.cell(row, column)) else {
            return CellInfo::default();
        };
        if let Some(formula) = &cell.formula {
            let note = match formula.kind {
                FormulaKind::SharedChild => {
                    Some("Shared formula: shown as written in the cell that defines it.")
                }
                FormulaKind::Array => Some("Array formula"),
                FormulaKind::DataTable => Some("Data table"),
                _ if self.results_may_be_stale() || cell.value == Value::Empty => {
                    Some("The result may be out of date until Excel recalculates.")
                }
                _ => None,
            };
            return CellInfo {
                input: format!("={}", formula.text),
                note,
            };
        }
        let (kind, _) = self.kind_and_font(cell.style);
        let input = match &cell.value {
            Value::Empty => String::new(),
            Value::Number(number) if kind.is_date() => {
                format_number(*number, NumberKind::DateTime, self.book.date1904())
                    .trim_end_matches(" 00:00")
                    .to_owned()
            }
            Value::Number(number) => crate::numfmt::editable_number(*number),
            Value::Bool(value) => if *value { "TRUE" } else { "FALSE" }.to_owned(),
            Value::Error(error) => error.to_string(),
            Value::Text(text) => input::quote_text(text, kind),
        };
        CellInfo { input, note: None }
    }

    /// Undoes the last edit; returns the sheet it changed.
    pub fn undo(&mut self) -> Option<usize> {
        let index = self.position.checked_sub(1)?;
        let op = self.history.get(index)?.clone();
        self.position = index;
        Some(self.apply(&op, false))
    }

    /// Redoes the next edit; returns the sheet it changed.
    pub fn redo(&mut self) -> Option<usize> {
        let op = self.history.get(self.position)?.clone();
        self.position += 1;
        Some(self.apply(&op, true))
    }

    /// Records `op` as the newest edit and applies it.
    fn push(&mut self, op: Op) -> usize {
        self.history.truncate(self.position);
        if self.saved.is_some_and(|saved| saved > self.position) {
            self.saved = None;
        }
        let sheet = self.apply(&op, true);
        self.history.push(op);
        self.position = self.history.len();
        sheet
    }

    fn apply(&mut self, op: &Op, forward: bool) -> usize {
        match op {
            Op::Cells { sheet, changes, .. } => {
                if let Some(target) = self.sheet_mut(*sheet) {
                    for change in changes {
                        let cell = if forward {
                            &change.after
                        } else {
                            &change.before
                        };
                        set_cell(target, change.row, change.column, cell.clone());
                    }
                }
                *sheet
            }
            Op::Rows {
                sheet,
                before,
                after,
            } => {
                if let Some(target) = self.sheet_mut(*sheet) {
                    target.rows = if forward {
                        after.clone()
                    } else {
                        before.clone()
                    };
                    target.touched = true;
                }
                *sheet
            }
        }
    }

    fn sheet_mut(&mut self, index: usize) -> Option<&mut Sheet> {
        self.sheets.get_mut(index)?.as_mut().map(Arc::make_mut)
    }

    /// The data a save needs.
    ///
    /// # Errors
    /// [`Refused`] when the workbook is read-only.
    pub fn save_job(&self) -> Result<SaveJob, Refused> {
        if let Some(reason) = self.read_only_reason() {
            return Err(Refused::new(reason));
        }
        Ok(SaveJob {
            book: Arc::clone(&self.book),
            sheets: self.sheets.clone(),
            styles: self.styles.clone(),
            values_changed: self.values_changed,
            path: self.path.clone(),
            stamp: self.stamp,
            position: self.position,
        })
    }

    /// Notes a finished save: the file now matches the history position the job was made at.
    pub fn finish_save(&mut self, saved: &Saved) {
        self.saved = Some(saved.position);
        self.saved_recalc |= saved.recalc;
        self.path.clone_from(&saved.path);
        self.stamp = saved.stamp;
    }

    /// Whether the open file changed on disk since it was opened or saved. Blocking.
    pub fn changed_on_disk(&self) -> bool {
        crate::stamp(&self.path) != self.stamp
    }
}

/// Sets or removes one cell and marks its row as edited.
fn set_cell(sheet: &mut Sheet, row: u32, column: u32, cell: Option<Cell>) {
    sheet.touched = true;
    match cell {
        Some(cell) => {
            sheet.note_column(column);
            let target = sheet.rows.entry(row).or_default();
            target.edited = true;
            target.cells.insert(column, cell);
        }
        None => {
            if let Some(target) = sheet.rows.get_mut(&row) {
                target.edited = true;
                target.cells.remove(&column);
                if target.cells.is_empty() && target.origin.is_none() {
                    sheet.rows.remove(&row);
                }
            }
        }
    }
}

impl SaveJob {
    /// The new package bytes, read back to check them. Blocking.
    ///
    /// # Errors
    /// An error building the package or reading it back.
    pub fn build(&self) -> Result<Vec<u8>, WorkbookError> {
        let bytes = write::build(&self.book, &self.sheets, &self.styles, self.values_changed)?;
        write::verify(&bytes, &self.sheets)?;
        Ok(bytes)
    }

    /// Writes the workbook. Blocking: call off the UI thread. The new package is read back
    /// before it replaces anything; nothing on disk changes when this fails.
    ///
    /// # Errors
    /// [`WorkbookError::Conflict`] when the file changed on disk (in place, without
    /// `overwrite`), [`WorkbookError::Save`] when it cannot be written, or an error building or
    /// checking the new package.
    pub fn run(self, target: &SaveTarget) -> Result<Saved, WorkbookError> {
        let path = match target {
            SaveTarget::InPlace { overwrite } => {
                if !overwrite && crate::stamp(&self.path) != self.stamp {
                    return Err(WorkbookError::Conflict);
                }
                self.path.clone()
            }
            SaveTarget::SaveAs { path, overwrite } => {
                if !overwrite && std::fs::symlink_metadata(path).is_ok() {
                    return Err(WorkbookError::Exists(path.clone()));
                }
                path.clone()
            }
        };
        if creso_ssh::is_remote(&path) {
            return Err(WorkbookError::Remote);
        }
        let bytes = self.build()?;
        creso_core::atomic_write_with_policy(&path, creso_core::ReadOnlyPolicy::Refuse, |file| {
            std::io::Write::write_all(file, &bytes)
        })?;
        Ok(Saved {
            stamp: crate::stamp(&path),
            path,
            position: self.position,
            recalc: self.values_changed,
        })
    }
}
