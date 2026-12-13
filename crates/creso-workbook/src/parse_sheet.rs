//! Reads a worksheet part into a [`Sheet`], remembering where every row and cell element is.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use quick_xml::events::{BytesStart, Event};

use crate::WorkbookError;
use crate::cellref::{CellRange, parse_cell};
use crate::model::{
    Cell, DataSpan, Features, Formula, FormulaKind, Origin, Row, RowOrigin, Sheet, Value,
};
use crate::xml::{self, Span};

/// Most cells one sheet may have.
pub(crate) const MAX_CELLS: usize = 3_000_000;

/// Which text of a cell is being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    Value,
    Formula,
    Inline,
}

/// The cell being read.
#[derive(Debug, Default)]
struct OpenCell {
    row: u32,
    column: u32,
    kind: String,
    style: u32,
    metadata: bool,
    tag: Span,
    value: String,
    formula: Option<(String, FormulaAttrs)>,
    inline: String,
}

#[derive(Debug, Default, Clone)]
struct FormulaAttrs {
    kind: Option<String>,
    range: Option<String>,
    shared_index: Option<String>,
}

/// Parser state.
struct State<'s> {
    strings: &'s [Arc<str>],
    rows: BTreeMap<u32, Row>,
    features: Features,
    data: Option<DataSpan>,
    dimension: Option<Span>,
    prefix: String,
    row: Option<(u32, Span)>,
    next_row: u32,
    next_column: u32,
    cell: Option<OpenCell>,
    capture: Option<Capture>,
    /// Phonetic runs inside inline strings are skipped.
    phonetic: usize,
    shared: HashMap<String, Arc<str>>,
    cells: usize,
    columns: u32,
}

/// Parses worksheet XML. Shared strings resolve against `strings`.
///
/// # Errors
/// [`WorkbookError::Invalid`] for malformed XML, [`WorkbookError::TooLarge`] for more than
/// [`MAX_CELLS`] cells.
pub(crate) fn parse(xml_text: Arc<str>, strings: &[Arc<str>]) -> Result<Sheet, WorkbookError> {
    let mut state = State {
        strings,
        rows: BTreeMap::new(),
        features: Features::default(),
        data: None,
        dimension: None,
        prefix: String::new(),
        row: None,
        next_row: 0,
        next_column: 0,
        cell: None,
        capture: None,
        phonetic: 0,
        shared: HashMap::new(),
        cells: 0,
        columns: 0,
    };
    let mut reader = xml::reader(&xml_text);
    let mut depth = 0usize;
    let mut in_data = false;
    loop {
        let (event, span) = xml::next(&mut reader, "worksheet")?;
        match event {
            Event::Start(start) => {
                depth += 1;
                if in_data {
                    state.start(&start, span, false)?;
                } else if depth == 2 && xml::tag_name(&start) == "sheetData" {
                    in_data = true;
                    xml::prefix(start.name().0).clone_into(&mut state.prefix);
                    state.data = Some(DataSpan::Open { tag: span, end: 0 });
                } else {
                    state.feature(&start, span, depth);
                }
            }
            Event::Empty(start) => {
                if in_data {
                    state.start(&start, span, true)?;
                } else if depth == 1 && xml::tag_name(&start) == "sheetData" {
                    xml::prefix(start.name().0).clone_into(&mut state.prefix);
                    state.data = Some(DataSpan::Empty { tag: span });
                } else {
                    state.feature(&start, span, depth + 1);
                }
            }
            Event::End(end) => {
                depth = depth.saturating_sub(1);
                let name = xml::local(end.name().0);
                if in_data && depth == 1 && name == "sheetData" {
                    in_data = false;
                    if let Some(DataSpan::Open { tag, .. }) = state.data {
                        state.data = Some(DataSpan::Open {
                            tag,
                            end: span.start,
                        });
                    }
                } else if in_data {
                    state.end(name, span);
                }
            }
            Event::Text(text) => {
                if let Some(target) = state.capture_target() {
                    target.push_str(&text.xml10_content());
                }
            }
            Event::GeneralRef(reference) => {
                if let Some(target) = state.capture_target() {
                    xml::push_ref(&reference, target);
                }
            }
            Event::CData(data) => {
                if let Some(target) = state.capture_target() {
                    target.push_str(&data.xml10_content());
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(Sheet {
        xml: xml_text,
        rows: state.rows,
        data: state.data,
        dimension: state.dimension,
        prefix: state.prefix,
        features: state.features,
        read_only: None,
        touched: false,
        columns: state.columns,
    })
}

impl State<'_> {
    /// The row a cell without a reference belongs to.
    fn current_row(&self) -> u32 {
        self.row
            .map_or_else(|| self.next_row.saturating_sub(1), |(row, _)| row)
    }

    fn capture_target(&mut self) -> Option<&mut String> {
        if self.phonetic > 0 {
            return None;
        }
        let capture = self.capture?;
        let cell = self.cell.as_mut()?;
        Some(match capture {
            Capture::Value => &mut cell.value,
            Capture::Formula => &mut cell.formula.as_mut()?.0,
            Capture::Inline => &mut cell.inline,
        })
    }

    /// An element inside `<sheetData>`.
    fn start(
        &mut self,
        start: &BytesStart<'_>,
        span: Span,
        empty: bool,
    ) -> Result<(), WorkbookError> {
        match xml::tag_name(start) {
            "row" => {
                let row = xml::attr(start, "r")
                    .and_then(|row| row.parse::<u32>().ok())
                    .and_then(|row| row.checked_sub(1))
                    .unwrap_or(self.next_row);
                self.next_row = row.saturating_add(1);
                self.next_column = 0;
                let origin = RowOrigin {
                    tag: span,
                    span,
                    row,
                };
                self.rows.entry(row).or_default().origin = Some(origin);
                if !empty {
                    self.row = Some((row, span));
                }
            }
            "c" => {
                let (row, column) = xml::attr(start, "r")
                    .and_then(|reference| parse_cell(&reference))
                    .unwrap_or_else(|| (self.current_row(), self.next_column));
                self.next_column = column.saturating_add(1);
                let cell = OpenCell {
                    row,
                    column,
                    kind: xml::attr(start, "t").unwrap_or_default(),
                    style: xml::attr(start, "s")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    metadata: xml::attr(start, "cm").is_some() || xml::attr(start, "vm").is_some(),
                    tag: span,
                    ..OpenCell::default()
                };
                self.cell = Some(cell);
                if empty {
                    self.finish_cell(span)?;
                }
            }
            "v" if !empty => self.capture = Some(Capture::Value),
            "f" => {
                let attrs = FormulaAttrs {
                    kind: xml::attr(start, "t"),
                    range: xml::attr(start, "ref"),
                    shared_index: xml::attr(start, "si"),
                };
                if let Some(cell) = self.cell.as_mut() {
                    cell.formula = Some((String::new(), attrs));
                }
                if !empty {
                    self.capture = Some(Capture::Formula);
                }
            }
            "t" if !empty && self.cell.is_some() => self.capture = Some(Capture::Inline),
            "rPh" if !empty => self.phonetic += 1,
            _ => {}
        }
        Ok(())
    }

    fn end(&mut self, name: &str, span: Span) {
        match name {
            "v" | "f" | "t" => self.capture = None,
            "rPh" => self.phonetic = self.phonetic.saturating_sub(1),
            "c" => {
                let _ = self.finish_cell(span);
            }
            "row" => {
                if let Some((row, tag)) = self.row.take()
                    && let Some(origin) =
                        self.rows.get_mut(&row).and_then(|row| row.origin.as_mut())
                {
                    origin.tag = tag;
                    origin.span = Span {
                        start: tag.start,
                        end: span.end,
                    };
                }
            }
            _ => {}
        }
    }

    fn finish_cell(&mut self, end: Span) -> Result<(), WorkbookError> {
        let Some(open) = self.cell.take() else {
            return Ok(());
        };
        self.cells += 1;
        if self.cells > MAX_CELLS {
            return Err(WorkbookError::TooLarge);
        }
        let formula = open
            .formula
            .as_ref()
            .map(|(text, attrs)| self.formula(&open, text, attrs));
        let value = self.value(&open);
        let span = Span {
            start: open.tag.start,
            end: end.end,
        };
        self.columns = self.columns.max(open.column.saturating_add(1));
        let row = self.rows.entry(open.row).or_default();
        row.cells.insert(
            open.column,
            Cell {
                value,
                formula,
                style: open.style,
                origin: Origin::Xml {
                    span,
                    row: open.row,
                    style: open.style,
                },
                metadata: open.metadata,
            },
        );
        Ok(())
    }

    fn formula(&mut self, cell: &OpenCell, text: &str, attrs: &FormulaAttrs) -> Formula {
        let range = attrs.range.as_deref().and_then(CellRange::parse);
        let kind = match attrs.kind.as_deref() {
            Some("shared") if attrs.range.is_some() && !text.is_empty() => {
                if let Some(index) = &attrs.shared_index {
                    self.shared.insert(index.clone(), Arc::from(text));
                }
                FormulaKind::SharedMaster
            }
            Some("shared") => FormulaKind::SharedChild,
            Some("array") => FormulaKind::Array,
            Some("dataTable") => FormulaKind::DataTable,
            _ => FormulaKind::Normal,
        };
        if matches!(kind, FormulaKind::Array | FormulaKind::DataTable) {
            let range = range.unwrap_or(CellRange {
                top: cell.row,
                left: cell.column,
                bottom: cell.row,
                right: cell.column,
            });
            self.features.arrays.push(range);
        }
        let text: Arc<str> = if kind == FormulaKind::SharedChild {
            attrs
                .shared_index
                .as_ref()
                .and_then(|index| self.shared.get(index).cloned())
                .unwrap_or_else(|| Arc::from(""))
        } else {
            Arc::from(text)
        };
        Formula { text, kind }
    }

    fn value(&self, cell: &OpenCell) -> Value {
        let raw = cell.value.as_str();
        match cell.kind.as_str() {
            "s" => raw
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|index| self.strings.get(index).cloned())
                .map_or(Value::Empty, Value::Text),
            "inlineStr" => Value::Text(Arc::from(xml::decode_xstring(&cell.inline))),
            "str" => Value::Text(Arc::from(xml::decode_xstring(raw))),
            "d" => Value::Text(Arc::from(raw)),
            "b" => Value::Bool(raw.trim() == "1" || raw.trim() == "true"),
            "e" => Value::Error(Arc::from(raw)),
            _ if raw.trim().is_empty() => Value::Empty,
            _ => raw
                .trim()
                .parse::<f64>()
                .map_or_else(|_| Value::Text(Arc::from(raw)), Value::Number),
        }
    }

    /// An element outside `<sheetData>` (`depth` 2 means a child of the root).
    fn feature(&mut self, start: &BytesStart<'_>, span: Span, depth: usize) {
        let features = &mut self.features;
        match (depth, xml::tag_name(start)) {
            (2, "dimension") => self.dimension = Some(span),
            (2, "sheetProtection") => features.protected = xml::flag(start, "sheet"),
            (3, "mergeCell") => {
                if let Some(range) =
                    xml::attr(start, "ref").and_then(|range| CellRange::parse(&range))
                {
                    features.merges.push(range);
                }
            }
            (2, "conditionalFormatting") => features.conditional = true,
            (2, "dataValidations") => features.validation = true,
            (2, "hyperlinks") => features.hyperlinks = true,
            (2, "autoFilter") => features.auto_filter = true,
            (2, "drawing" | "picture") => features.drawing = true,
            (2, "legacyDrawing" | "legacyDrawingHF") => features.comments = true,
            (2, "tableParts") => features.tables = true,
            (2, "rowBreaks") => features.row_breaks = true,
            (2, "protectedRanges") => features.protected_ranges = true,
            (2, "oleObjects" | "controls") => features.controls = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
