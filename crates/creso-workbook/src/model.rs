//! The cells of a loaded sheet. Cells read from the file remember where their XML is, so a
//! save copies them unchanged unless they were edited, restyled, or moved.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::cellref::CellRange;
use crate::xml::Span;

/// A cell's value (a formula's cached result for formula cells).
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(Arc<str>),
    Bool(bool),
    /// An error value such as `#DIV/0!`.
    Error(Arc<str>),
}

/// How a formula is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormulaKind {
    Normal,
    /// Defines a shared formula other cells use.
    SharedMaster,
    /// Uses a shared formula defined in another cell (the text is the defining cell's).
    SharedChild,
    Array,
    DataTable,
}

/// A cell's formula.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formula {
    /// The formula without its leading `=`.
    pub text: Arc<str>,
    pub kind: FormulaKind,
}

/// Where a cell came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Read from the file: its element, row, and style there.
    Xml { span: Span, row: u32, style: u32 },
    /// Typed or pasted in CresoEdit.
    Edited,
}

/// One cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub(crate) value: Value,
    pub(crate) formula: Option<Formula>,
    pub(crate) style: u32,
    pub(crate) origin: Origin,
    /// Has cell or value metadata (dynamic arrays, rich values): never edited here.
    pub(crate) metadata: bool,
}

impl Cell {
    pub const fn value(&self) -> &Value {
        &self.value
    }

    pub const fn formula(&self) -> Option<&Formula> {
        self.formula.as_ref()
    }

    pub const fn style(&self) -> u32 {
        self.style
    }

    /// A new cell typed in CresoEdit.
    pub(crate) const fn edited(value: Value, formula: Option<Formula>, style: u32) -> Self {
        Self {
            value,
            formula,
            style,
            origin: Origin::Edited,
            metadata: false,
        }
    }
}

/// Where a row came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowOrigin {
    /// The row's start tag and whole element.
    pub(crate) tag: Span,
    pub(crate) span: Span,
    /// Its row index in the file.
    pub(crate) row: u32,
}

/// One row: its cells by column.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Row {
    pub(crate) cells: BTreeMap<u32, Cell>,
    pub(crate) origin: Option<RowOrigin>,
    /// A cell of the row changed since it was read.
    pub(crate) edited: bool,
}

/// The `<sheetData>` element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DataSpan {
    /// `<sheetData>…</sheetData>`: the start tag and where the end tag starts.
    Open { tag: Span, end: u32 },
    /// `<sheetData/>`.
    Empty { tag: Span },
}

/// Content of a sheet that refers to cells by position or that the grid does not show.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags read from the file"
)]
#[derive(Debug, Clone, Default)]
pub(crate) struct Features {
    pub(crate) protected: bool,
    pub(crate) merges: Vec<CellRange>,
    /// Array formulas and data tables.
    pub(crate) arrays: Vec<CellRange>,
    pub(crate) table_headers: Vec<CellRange>,
    pub(crate) tables: bool,
    pub(crate) auto_filter: bool,
    pub(crate) conditional: bool,
    pub(crate) validation: bool,
    pub(crate) hyperlinks: bool,
    pub(crate) drawing: bool,
    pub(crate) comments: bool,
    pub(crate) row_breaks: bool,
    pub(crate) protected_ranges: bool,
    pub(crate) controls: bool,
}

impl Features {
    /// What the grid does not show, for the "kept, not shown" note.
    pub(crate) fn hidden_content(&self) -> Vec<&'static str> {
        [
            (self.conditional, "conditional formatting"),
            (self.validation, "data validation"),
            (self.hyperlinks, "hyperlinks"),
            (self.drawing, "charts, images, or shapes"),
            (self.comments, "comments"),
            (self.controls, "form controls"),
        ]
        .into_iter()
        .filter_map(|(present, name)| present.then_some(name))
        .collect()
    }

    /// What moving rows would break.
    pub(crate) fn row_references(&self) -> Vec<&'static str> {
        [
            (!self.merges.is_empty(), "merged cells"),
            (!self.arrays.is_empty(), "array formulas"),
            (self.tables, "tables"),
            (self.auto_filter, "the filter"),
            (self.conditional, "conditional formatting"),
            (self.validation, "data validation"),
            (self.hyperlinks, "hyperlinks"),
            (self.drawing, "charts, images, or shapes"),
            (self.comments, "comments"),
            (self.row_breaks, "page breaks"),
            (self.protected_ranges, "protected ranges"),
            (self.controls, "form controls"),
        ]
        .into_iter()
        .filter_map(|(present, name)| present.then_some(name))
        .collect()
    }
}

/// A loaded sheet.
#[derive(Debug, Clone)]
pub struct Sheet {
    pub(crate) xml: Arc<str>,
    pub(crate) rows: BTreeMap<u32, Row>,
    pub(crate) data: Option<DataSpan>,
    /// The `<dimension>` element, rewritten when the used range changes.
    pub(crate) dimension: Option<Span>,
    /// Namespace prefix of the sheet's elements (`x:` or empty).
    pub(crate) prefix: String,
    pub(crate) features: Features,
    /// Why the sheet cannot be edited, if it cannot.
    pub(crate) read_only: Option<String>,
    /// A cell or row changed since it was read: the part is written again.
    pub(crate) touched: bool,
    /// One past the last used column.
    pub(crate) columns: u32,
}

impl Sheet {
    /// One past the last row with a cell or row element.
    pub fn row_count(&self) -> u32 {
        self.rows
            .last_key_value()
            .map_or(0, |(row, _)| row.saturating_add(1))
    }

    /// One past the last used column.
    pub const fn column_count(&self) -> u32 {
        self.columns
    }

    pub fn cell(&self, row: u32, column: u32) -> Option<&Cell> {
        self.rows.get(&row)?.cells.get(&column)
    }

    /// Why the sheet is read-only, if it is.
    pub fn read_only_reason(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    /// Content of this sheet that is kept but not shown.
    pub fn hidden_content(&self) -> Vec<&'static str> {
        self.features.hidden_content()
    }

    /// Whether any cell of the sheet has a formula.
    pub fn has_formulas(&self) -> bool {
        self.rows
            .values()
            .flat_map(|row| row.cells.values())
            .any(|cell| cell.formula.is_some())
    }

    /// Why cell (`row`, `column`) cannot be edited, if it cannot.
    pub fn edit_blocker(&self, row: u32, column: u32) -> Option<String> {
        if let Some(reason) = &self.read_only {
            return Some(reason.clone());
        }
        let features = &self.features;
        if let Some(merge) = features
            .merges
            .iter()
            .find(|merge| merge.contains(row, column) && (merge.top, merge.left) != (row, column))
        {
            return Some(format!(
                "This cell is hidden by the merged cells {}. Edit {} instead.",
                merge.name(),
                crate::cellref::cell_name(merge.top, merge.left)
            ));
        }
        if let Some(array) = features
            .arrays
            .iter()
            .find(|array| array.contains(row, column))
        {
            return Some(format!(
                "This cell belongs to the array formula or data table {}. Edit it in Excel.",
                array.name()
            ));
        }
        if features
            .table_headers
            .iter()
            .any(|header| header.contains(row, column))
        {
            return Some(
                "This cell names a table column. Rename table columns in Excel so the table stays valid."
                    .into(),
            );
        }
        let cell = self.cell(row, column)?;
        if cell.metadata {
            return Some("This cell holds a dynamic array or rich value. Edit it in Excel.".into());
        }
        if cell
            .formula
            .as_ref()
            .is_some_and(|formula| formula.kind == FormulaKind::SharedMaster)
        {
            return Some(
                "Other cells share this cell's formula. Editing it here would break them; edit it in Excel."
                    .into(),
            );
        }
        None
    }

    /// Why rows of this sheet cannot be moved (sorted, inserted), if they cannot.
    pub(crate) fn row_move_blocker(&self) -> Option<String> {
        if let Some(reason) = &self.read_only {
            return Some(reason.clone());
        }
        let mut references = self.features.row_references();
        if self.has_formulas() {
            references.insert(0, "formulas");
        }
        if references.is_empty() {
            return None;
        }
        Some(format!(
            "Moving rows here could break {}. Sort or insert rows in Excel.",
            join(&references)
        ))
    }

    /// Recomputes the used column count after cells were added.
    pub(crate) fn note_column(&mut self, column: u32) {
        self.columns = self.columns.max(column.saturating_add(1));
    }
}

/// `a`, `a and b`, `a, b, and c`.
pub(crate) fn join(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}
