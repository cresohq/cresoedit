//! Building the saved package: untouched entries are copied as they are (still compressed),
//! changed parts are written again, and the result is read back before it is used.

mod cells;

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write as _};
use std::sync::Arc;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::book::Xlsx;
use crate::model::Sheet;
use crate::styles::{StyleEdits, Styles};
use crate::xml::{self, Span};
use crate::{Workbook, WorkbookError};

/// Byte-range replacements in one text, applied in order of position.
struct Splice<'a> {
    text: &'a str,
    edits: Vec<(Span, String)>,
}

impl<'a> Splice<'a> {
    const fn new(text: &'a str) -> Self {
        Self {
            text,
            edits: Vec::new(),
        }
    }

    fn replace(&mut self, span: Span, with: String) {
        self.edits.push((span, with));
    }

    fn insert(&mut self, at: u32, with: String) {
        self.edits.push((Span { start: at, end: at }, with));
    }

    fn finish(mut self) -> String {
        self.edits.sort_by_key(|(span, _)| (span.start, span.end));
        let mut out = String::with_capacity(self.text.len() + 256);
        let mut last = 0usize;
        for (span, with) in self.edits {
            let range = span.range();
            if range.start < last {
                continue;
            }
            out.push_str(self.text.get(last..range.start).unwrap_or_default());
            out.push_str(&with);
            last = range.end;
        }
        out.push_str(self.text.get(last..).unwrap_or_default());
        out
    }
}

/// Builds the new package bytes.
///
/// # Errors
/// [`WorkbookError::ReadOnly`] for workbooks that cannot be written, or a ZIP error.
pub(crate) fn build(
    book: &Workbook,
    sheets: &[Option<Arc<Sheet>>],
    styles: &StyleEdits,
    values_changed: bool,
) -> Result<Vec<u8>, WorkbookError> {
    let xlsx = book
        .xlsx()
        .ok_or_else(|| WorkbookError::ReadOnly("This workbook cannot be saved.".into()))?;
    let mut replaced: HashMap<String, String> = HashMap::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let (Some(sheet), Some(Some(part))) = (sheet, xlsx.parts.get(index)) else {
            continue;
        };
        if sheet.touched {
            replaced.insert(part.to_ascii_lowercase(), cells::sheet_xml(sheet));
        }
    }
    if !styles.is_empty()
        && let Some(part) = &xlsx.styles_part
    {
        replaced.insert(part.to_ascii_lowercase(), styles_xml(&book.styles, styles));
    }
    let mut dropped = HashSet::new();
    if values_changed {
        replaced.insert(xlsx.workbook_part.to_ascii_lowercase(), workbook_xml(xlsx));
        if let Some((part, rel)) = &xlsx.calc_chain {
            dropped.insert(part.to_ascii_lowercase());
            let mut rels = Splice::new(&xlsx.rels_xml);
            rels.replace(*rel, String::new());
            replaced.insert(xlsx.rels_part.to_ascii_lowercase(), rels.finish());
            if let Some(span) = xlsx.calc_chain_override {
                let mut types = Splice::new(&xlsx.content_types);
                types.replace(span, String::new());
                replaced.insert("[content_types].xml".into(), types.finish());
            }
        }
    }
    write_package(xlsx, &replaced, &dropped)
}

fn write_package(
    xlsx: &Xlsx,
    replaced: &HashMap<String, String>,
    dropped: &HashSet<String>,
) -> Result<Vec<u8>, WorkbookError> {
    let zip_error = |error: zip::result::ZipError| {
        WorkbookError::Invalid(format!("writing the package: {error}"))
    };
    let mut archive = xlsx.package.archive();
    let names = xlsx.package.names();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (index, name) in names.iter().enumerate().take(xlsx.package.len()) {
        let key = name.to_ascii_lowercase();
        if dropped.contains(&key) {
            continue;
        }
        if let Some(text) = replaced.get(&key) {
            writer
                .start_file(name.as_str(), options)
                .map_err(zip_error)?;
            writer.write_all(text.as_bytes())?;
        } else {
            let file = archive.by_index_raw(index).map_err(zip_error)?;
            writer.raw_copy_file(file).map_err(zip_error)?;
        }
    }
    Ok(writer.finish().map_err(zip_error)?.into_inner())
}

/// The style table with the derived fonts and formats appended.
fn styles_xml(styles: &Styles, edits: &StyleEdits) -> String {
    let text = styles.xml();
    let mut splice = Splice::new(text);
    for (container, added, existing) in [
        (
            styles.fonts_container,
            edits
                .fonts
                .iter()
                .map(|(xml, _)| xml.as_str())
                .collect::<String>(),
            styles.font_count() + edits.fonts.len(),
        ),
        (
            styles.xfs_container,
            edits
                .xfs
                .iter()
                .map(|(xml, _, _)| xml.as_str())
                .collect::<String>(),
            styles.xf_count() + edits.xfs.len(),
        ),
    ] {
        let Some(container) = container.filter(|_| !added.is_empty()) else {
            continue;
        };
        let tag = container.tag.text(text);
        if let Some(counted) = xml::set_attr(tag, "count", Some(&existing.to_string())) {
            splice.replace(container.tag, counted);
        }
        splice.insert(container.end, added);
    }
    splice.finish()
}

/// The workbook part asking Excel to recalculate everything when it opens.
fn workbook_xml(xlsx: &Xlsx) -> String {
    let text = &xlsx.workbook_xml;
    let mut splice = Splice::new(text);
    match xlsx.calc_pr {
        Some(span) => {
            if let Some(tag) = xml::set_attr(span.text(text), "fullCalcOnLoad", Some("1")) {
                splice.replace(span, tag);
            }
        }
        None => splice.insert(
            xlsx.calc_pr_at,
            format!("<{}calcPr fullCalcOnLoad=\"1\"/>", xlsx.prefix),
        ),
    }
    splice.finish()
}

/// Reads the new package back: the workbook, its styles, and every rewritten sheet must
/// parse, with the same sheets as before.
///
/// # Errors
/// [`WorkbookError::Invalid`] when the new package does not read back.
pub(crate) fn verify(bytes: &[u8], sheets: &[Option<Arc<Sheet>>]) -> Result<(), WorkbookError> {
    let reopened = crate::book::open(Arc::from(bytes)).map_err(|error| {
        WorkbookError::Invalid(format!("the saved copy did not read back ({error})"))
    })?;
    if reopened.sheets.len() != sheets.len() {
        return Err(WorkbookError::Invalid("the saved copy lost a sheet".into()));
    }
    for (index, sheet) in sheets.iter().enumerate() {
        let Some(sheet) = sheet.as_deref().filter(|sheet| sheet.touched) else {
            continue;
        };
        let part = reopened
            .xlsx
            .parts
            .get(index)
            .and_then(Option::as_deref)
            .ok_or_else(|| WorkbookError::Invalid("the saved copy lost a sheet".into()))?;
        let text = reopened
            .xlsx
            .package
            .read_text(part)?
            .ok_or_else(|| WorkbookError::Invalid("the saved copy lost a sheet".into()))?;
        let parsed = crate::parse_sheet::parse(Arc::from(text), &reopened.xlsx.strings)?;
        let cells = |sheet: &Sheet| {
            sheet
                .rows
                .values()
                .map(|row| row.cells.len())
                .sum::<usize>()
        };
        if cells(&parsed) != cells(sheet) {
            return Err(WorkbookError::Invalid("the saved copy lost cells".into()));
        }
    }
    Ok(())
}
