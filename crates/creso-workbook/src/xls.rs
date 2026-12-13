//! Legacy binary `.xls` workbooks, read through `calamine` and always read-only.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use calamine::{Data, Reader as _, Xls, open_workbook_from_rs};

use crate::model::{Cell, Features, Formula, FormulaKind, Origin, Row, Sheet, Value};
use crate::parse_sheet::MAX_CELLS;
use crate::styles::Styles;
use crate::xml::Span;
use crate::{Format, SheetInfo, Source, Workbook, WorkbookError};

/// Why `.xls` workbooks cannot be edited.
const READ_ONLY: &str =
    "Legacy .xls workbooks open read-only. Save a copy as .xlsx in Excel to edit it here.";

/// Synthetic cell formats for `.xls` values: general, date, date and time, time.
const DATE_STYLE: u32 = 1;
const DATE_TIME_STYLE: u32 = 2;
const TIME_STYLE: u32 = 3;

fn reader(bytes: Arc<[u8]>) -> Result<Xls<Cursor<Arc<[u8]>>>, WorkbookError> {
    open_workbook_from_rs(Cursor::new(bytes)).map_err(|error: calamine::XlsError| {
        let message = error.to_string();
        if message.to_ascii_lowercase().contains("password") {
            WorkbookError::Encrypted
        } else {
            WorkbookError::Legacy(message)
        }
    })
}

/// Opens an `.xls` workbook held in `bytes`.
///
/// # Errors
/// [`WorkbookError::Legacy`] when `calamine` cannot read it.
pub(crate) fn open(
    path: PathBuf,
    bytes: Arc<[u8]>,
    stamp: Option<(u64, SystemTime)>,
) -> Result<Workbook, WorkbookError> {
    let workbook = reader(Arc::clone(&bytes))?;
    let sheets = workbook
        .sheets_metadata()
        .iter()
        .filter(|sheet| sheet.typ == calamine::SheetType::WorkSheet)
        .map(|sheet| SheetInfo {
            name: sheet.name.clone(),
            hidden: sheet.visible != calamine::SheetVisible::Visible,
        })
        .collect();
    Ok(Workbook {
        path,
        format: Format::Xls,
        sheets,
        date1904: false,
        calc_on_load: false,
        read_only: Some(READ_ONLY.to_owned()),
        unsupported: Vec::new(),
        styles: Arc::new(Styles::for_dates([14, 22, 21])),
        source: Source::Xls(bytes),
        stamp,
    })
}

/// Reads sheet `name` with its values and formulas.
///
/// # Errors
/// [`WorkbookError::Legacy`] when the sheet cannot be read, [`WorkbookError::TooLarge`] for
/// too many cells.
pub(crate) fn load_sheet(
    bytes: Arc<[u8]>,
    name: &str,
    read_only: Option<String>,
) -> Result<Sheet, WorkbookError> {
    let mut workbook = reader(bytes)?;
    let range = workbook
        .worksheet_range(name)
        .map_err(|error| WorkbookError::Legacy(error.to_string()))?;
    let formulas = workbook.worksheet_formula(name).ok();
    let mut rows: BTreeMap<u32, Row> = BTreeMap::new();
    let mut columns = 0;
    let (top, left) = range.start().unwrap_or((0, 0));
    let mut count = 0usize;
    for (row, column, data) in range.used_cells() {
        count += 1;
        if count > MAX_CELLS {
            return Err(WorkbookError::TooLarge);
        }
        let (row, column) = (top + to_u32(row), left + to_u32(column));
        let (value, style) = convert(data);
        columns = columns.max(column + 1);
        rows.entry(row)
            .or_default()
            .cells
            .insert(column, cell(value, None, style));
    }
    if let Some(formulas) = formulas {
        let (top, left) = formulas.start().unwrap_or((0, 0));
        for (row, column, text) in formulas.used_cells() {
            if text.is_empty() {
                continue;
            }
            let (row, column) = (top + to_u32(row), left + to_u32(column));
            columns = columns.max(column + 1);
            let formula = Formula {
                text: Arc::from(text.as_str()),
                kind: FormulaKind::Normal,
            };
            let cells = &mut rows.entry(row).or_default().cells;
            match cells.get_mut(&column) {
                Some(existing) => existing.formula = Some(formula),
                None => {
                    cells.insert(column, cell(Value::Empty, Some(formula), 0));
                }
            }
        }
    }
    Ok(Sheet {
        xml: Arc::from(""),
        rows,
        data: None,
        dimension: None,
        prefix: String::new(),
        features: Features::default(),
        read_only: Some(read_only.unwrap_or_else(|| READ_ONLY.to_owned())),
        touched: false,
        columns,
    })
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

const fn cell(value: Value, formula: Option<Formula>, style: u32) -> Cell {
    Cell {
        value,
        formula,
        style,
        origin: Origin::Xml {
            span: Span { start: 0, end: 0 },
            row: 0,
            style,
        },
        metadata: false,
    }
}

/// A `calamine` value as a cell value and synthetic style.
fn convert(data: &Data) -> (Value, u32) {
    match data {
        Data::Empty => (Value::Empty, 0),
        #[expect(
            clippy::cast_precision_loss,
            reason = "spreadsheet numbers are doubles"
        )]
        Data::Int(value) => (Value::Number(*value as f64), 0),
        Data::Float(value) => (Value::Number(*value), 0),
        Data::String(text) | Data::DateTimeIso(text) | Data::DurationIso(text) => {
            (Value::Text(Arc::from(text.as_str())), 0)
        }
        Data::Bool(value) => (Value::Bool(*value), 0),
        Data::Error(error) => (Value::Error(Arc::from(error.to_string())), 0),
        Data::DateTime(moment) => {
            let serial = moment.as_f64();
            let style = if moment.is_duration() || serial < 1.0 {
                TIME_STYLE
            } else if serial.fract() == 0.0 {
                DATE_STYLE
            } else {
                DATE_TIME_STYLE
            };
            (Value::Number(serial), style)
        }
    }
}
