//! Reading cells as the grid shows them, and filtering rows, from a snapshot that can move
//! to a background thread.

use std::sync::Arc;

use super::{CellDisplay, Look};
use crate::Workbook;
use crate::model::{Cell, Sheet, Value};
use crate::numfmt::format_number;
use crate::styles::StyleEdits;

/// A loaded sheet with what is needed to show its cells, cheap to clone.
#[derive(Debug, Clone)]
pub struct SheetReader {
    pub(super) book: Arc<Workbook>,
    pub(super) sheet: Arc<Sheet>,
    pub(super) styles: StyleEdits,
    pub(super) stale: bool,
}

impl SheetReader {
    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }

    /// Cell (`row`, `column`) as the grid shows it.
    pub fn display(&self, row: u32, column: u32) -> Option<CellDisplay> {
        let cell = self.sheet.cell(row, column)?;
        Some(display_cell(&self.book, &self.styles, self.stale, cell))
    }

    /// The rows with a cell whose shown text contains `query` (ignoring case), in order.
    pub fn filter_rows(&self, query: &str) -> Vec<u32> {
        let needle = query.to_lowercase();
        self.sheet
            .rows
            .iter()
            .filter(|(_, row)| {
                row.cells.values().any(|cell| {
                    display_cell(&self.book, &self.styles, self.stale, cell)
                        .text
                        .to_lowercase()
                        .contains(&needle)
                })
            })
            .map(|(index, _)| *index)
            .collect()
    }
}

/// Whether sheets other than one have formulas that could refer to its rows: loaded sheets
/// are checked as edited, the others from the file. Cheap to clone; run it off the UI thread.
#[derive(Debug, Clone)]
pub struct FormulaCheck {
    pub(super) book: Arc<Workbook>,
    pub(super) sheets: Vec<Option<Arc<Sheet>>>,
    pub(super) sheet: usize,
}

impl FormulaCheck {
    /// Runs the check. Blocking: reads the sheets that are not loaded.
    ///
    /// # Errors
    /// An error reading a sheet part.
    pub fn run(&self) -> Result<bool, crate::WorkbookError> {
        for (index, loaded) in self.sheets.iter().enumerate() {
            if index == self.sheet {
                continue;
            }
            let has = match loaded {
                Some(sheet) => sheet.has_formulas(),
                None => self.book.part_has_formulas(index)?,
            };
            if has {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// A cell as the grid shows it: its value in its number format, or the formula when it has
/// no cached result yet.
pub(super) fn display_cell(
    book: &Workbook,
    styles: &StyleEdits,
    stale: bool,
    cell: &Cell,
) -> CellDisplay {
    let (kind, font) = book.styles.look(styles, cell.style);
    let mut look = Look {
        bold: font.bold,
        italic: font.italic,
        underline: font.underline,
        formula: cell.formula.is_some(),
        ..Look::default()
    };
    let text = match &cell.value {
        Value::Empty => cell
            .formula
            .as_ref()
            .map_or_default(|formula| format!("={}", formula.text)),
        Value::Number(number) => {
            look.number = true;
            format_number(*number, kind, book.date1904())
        }
        Value::Text(text) => text.to_string(),
        Value::Bool(value) => {
            look.number = true;
            if *value { "TRUE" } else { "FALSE" }.to_owned()
        }
        Value::Error(error) => {
            look.error = true;
            error.to_string()
        }
    };
    look.stale = look.formula && (stale || matches!(cell.value, Value::Empty));
    CellDisplay { text, look }
}
