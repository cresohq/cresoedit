//! Excel workbooks for the Creso Tables grid: reading `.xlsx`/`.xlsm` (and legacy `.xls`,
//! read-only), cell edits with undo and redo, and saving that keeps everything it did not
//! change.
//!
//! An `.xlsx` package stays in memory as the bytes it was read from. Sheets are parsed one at a
//! time on demand, and every row and cell remembers where its XML is. Saving copies untouched
//! ZIP entries, rows, and cells byte for byte and writes only what changed: edited rows, new
//! cell formats appended to the style table, and the workbook's request to recalculate. The
//! result is read back before it replaces the file. Formulas are kept and shown with their
//! cached results; nothing is ever recalculated here.

mod book;
pub mod cellref;
mod model;
mod numfmt;
mod package;
mod parse_sheet;
mod session;
mod strings;
mod styles;
mod write;
mod xls;
mod xml;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

pub use model::{Cell, Formula, FormulaKind, Sheet, Value};
pub use numfmt::{NumberKind, format_number, general};
pub use session::{
    CellDisplay, CellInfo, FormulaCheck, Look, LookToggle, SaveJob, SaveTarget, Saved, Session,
    SheetReader,
};
pub use styles::FontLook;

/// Largest workbook file that is opened (it is kept in memory while the tab is open).
pub const MAX_FILE: u64 = 150 * 1024 * 1024;

/// What can go wrong opening, reading, or saving a workbook.
#[derive(Debug, thiserror::Error)]
pub enum WorkbookError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("The workbook is too large to open here.")]
    TooLarge,
    #[error("This workbook is password-protected. Remove the password in Excel to open it here.")]
    Encrypted,
    #[error("This is not a workbook CresoEdit can read: {0}")]
    Invalid(String),
    #[error("Workbooks on SSH hosts cannot be opened yet.")]
    Remote,
    #[error("The legacy workbook could not be read: {0}")]
    Legacy(String),
    #[error("The file changed on disk since it was opened.")]
    Conflict,
    #[error("“{}” already exists. Choose another name.", .0.display())]
    Exists(PathBuf),
    #[error("{0}")]
    ReadOnly(String),
    #[error("{0}")]
    Save(#[from] creso_core::CoreError),
}

/// An edit that was not made, with the reason to show.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

impl Refused {
    pub(crate) fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

/// The file format of a workbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Xlsx,
    /// Macro-enabled workbook (macros are kept and never run).
    Xlsm,
    /// Legacy binary workbook, read-only.
    Xls,
}

impl Format {
    /// The file extension that keeps this format.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Xlsx => "xlsx",
            Self::Xlsm => "xlsm",
            Self::Xls => "xls",
        }
    }
}

/// A sheet's name and whether Excel hides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetInfo {
    pub name: String,
    pub hidden: bool,
}

/// Where sheets are read from.
#[derive(Debug, Clone)]
enum Source {
    Xlsx(Box<book::Xlsx>),
    Xls(Arc<[u8]>),
}

/// An opened workbook: its sheets and shared tables. Sheets load with [`Workbook::load_sheet`].
#[derive(Debug, Clone)]
pub struct Workbook {
    path: PathBuf,
    format: Format,
    sheets: Vec<SheetInfo>,
    date1904: bool,
    calc_on_load: bool,
    read_only: Option<String>,
    unsupported: Vec<String>,
    styles: Arc<styles::Styles>,
    source: Source,
    stamp: Option<(u64, SystemTime)>,
}

/// Whether `path` names a workbook this crate opens (`.xlsx`, `.xlsm`, `.xls`).
pub fn is_workbook_path(path: &Path) -> bool {
    format_of(path).is_some()
}

fn format_of(path: &Path) -> Option<Format> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "xlsx" => Some(Format::Xlsx),
        "xlsm" => Some(Format::Xlsm),
        "xls" => Some(Format::Xls),
        _ => None,
    }
}

/// Size and modification time of a file, to notice changes by other programs.
pub(crate) fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

impl Workbook {
    /// Opens the workbook at `path`. Blocking: call off the UI thread.
    ///
    /// # Errors
    /// [`WorkbookError::Remote`] for SSH paths, [`WorkbookError::TooLarge`] above
    /// [`MAX_FILE`], or the error reading the package.
    pub fn open(path: &Path) -> Result<Self, WorkbookError> {
        if creso_ssh::is_remote(path) {
            return Err(WorkbookError::Remote);
        }
        let metadata = std::fs::metadata(path)?;
        if metadata.len() > MAX_FILE {
            return Err(WorkbookError::TooLarge);
        }
        let stamp = metadata
            .modified()
            .ok()
            .map(|modified| (metadata.len(), modified));
        let bytes: Arc<[u8]> = Arc::from(std::fs::read(path)?);
        Self::from_bytes(path.to_path_buf(), bytes, stamp)
    }

    /// Opens a workbook from its file bytes (`path` names it and picks the format).
    ///
    /// # Errors
    /// As [`Self::open`].
    pub fn from_bytes(
        path: PathBuf,
        bytes: Arc<[u8]>,
        stamp: Option<(u64, SystemTime)>,
    ) -> Result<Self, WorkbookError> {
        let zip = bytes.starts_with(b"PK");
        let format = match format_of(&path) {
            Some(Format::Xls) if !zip => return xls::open(path, bytes, stamp),
            Some(Format::Xlsm) => Format::Xlsm,
            _ => Format::Xlsx,
        };
        let opened = book::open(bytes)?;
        Ok(Self {
            path,
            format,
            sheets: opened.sheets,
            date1904: opened.date1904,
            calc_on_load: opened.calc_on_load,
            read_only: opened.read_only,
            unsupported: opened.unsupported,
            styles: Arc::clone(&opened.xlsx.styles),
            source: Source::Xlsx(Box::new(opened.xlsx)),
            stamp,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub const fn format(&self) -> Format {
        self.format
    }

    pub fn sheets(&self) -> &[SheetInfo] {
        &self.sheets
    }

    /// Why the whole workbook is read-only, if it is.
    pub fn read_only_reason(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    /// Content of the workbook that is kept when saving but not shown.
    pub fn unsupported(&self) -> &[String] {
        &self.unsupported
    }

    /// Everything kept but not shown, for the workbook and `sheet`, each named once (a
    /// comment is both a package part and a mark in its sheet).
    pub fn kept_unshown<'a>(&'a self, sheet: Option<&'a Sheet>) -> Vec<&'a str> {
        let mut kept: Vec<&str> = self.unsupported.iter().map(String::as_str).collect();
        for name in sheet.map_or_default(Sheet::hidden_content) {
            if !kept.contains(&name) {
                kept.push(name);
            }
        }
        kept
    }

    /// Whether the file asks Excel to recalculate on open, so cached results may be stale.
    pub const fn recalc_pending(&self) -> bool {
        self.calc_on_load
    }

    pub const fn date1904(&self) -> bool {
        self.date1904
    }

    /// Reads sheet `index`. Blocking: call off the UI thread.
    ///
    /// # Errors
    /// [`WorkbookError::Invalid`] when the sheet is missing or malformed,
    /// [`WorkbookError::TooLarge`] when it has too many cells.
    pub fn load_sheet(&self, index: usize) -> Result<Sheet, WorkbookError> {
        let name = self
            .sheets
            .get(index)
            .map(|sheet| sheet.name.clone())
            .ok_or_else(|| WorkbookError::Invalid("no such sheet".into()))?;
        match &self.source {
            Source::Xls(bytes) => xls::load_sheet(Arc::clone(bytes), &name, self.read_only.clone()),
            Source::Xlsx(xlsx) => {
                let part = xlsx
                    .parts
                    .get(index)
                    .and_then(Option::as_deref)
                    .ok_or_else(|| WorkbookError::Invalid(format!("sheet “{name}” has no part")))?;
                let text = xlsx
                    .package
                    .read_text(part)?
                    .ok_or_else(|| WorkbookError::Invalid(format!("sheet “{name}” is missing")))?;
                let mut sheet = parse_sheet::parse(Arc::from(text), &xlsx.strings)?;
                if sheet.features.tables {
                    sheet.features.table_headers = book::table_headers(&xlsx.package, part)?;
                }
                sheet.read_only = self.read_only.clone().or_else(|| {
                    sheet.features.protected.then(|| {
                        "This sheet is protected. Remove the protection in Excel to edit it here."
                            .to_owned()
                    })
                });
                Ok(sheet)
            }
        }
    }

    /// Whether the file's part of sheet `index` has formulas. Blocking.
    ///
    /// # Errors
    /// As [`Self::load_sheet`].
    pub(crate) fn part_has_formulas(&self, index: usize) -> Result<bool, WorkbookError> {
        let Some(part) = self
            .xlsx()
            .and_then(|xlsx| xlsx.parts.get(index)?.as_deref())
        else {
            return Ok(false);
        };
        let Some(xlsx) = self.xlsx() else {
            return Ok(false);
        };
        Ok(xlsx.package.read_text(part)?.is_some_and(|text| {
            ["<f>", "<f ", ":f>", ":f "]
                .iter()
                .any(|tag| text.contains(tag))
        }))
    }

    fn xlsx(&self) -> Option<&book::Xlsx> {
        match &self.source {
            Source::Xlsx(xlsx) => Some(xlsx),
            Source::Xls(_) => None,
        }
    }

    /// Why rows cannot be moved anywhere in this workbook, if they cannot.
    fn row_move_blocker(&self) -> Option<String> {
        if let Some(reason) = &self.read_only {
            return Some(reason.clone());
        }
        let xlsx = self.xlsx()?;
        if xlsx.defined_names {
            return Some(
                "This workbook has named ranges that could point at these rows. Sort or insert rows in Excel."
                    .into(),
            );
        }
        if xlsx.cross_sheet_objects {
            return Some(
                "Charts, pivot tables, or links in this workbook could point at these rows. Sort or insert rows in Excel."
                    .into(),
            );
        }
        None
    }
}

#[cfg(test)]
mod tests;
