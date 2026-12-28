//! Builds `.xlsx` packages from XML snippets for tests.

use std::fmt::Write as _;
use std::io::{Cursor, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zip::write::SimpleFileOptions;

use crate::{Workbook, WorkbookError};

pub(crate) const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// Default styles: font 0 plain, font 1 bold; formats 0 general, 1 `yyyy-mm-dd`, 2 bold,
/// 3 built-in date (14), 4 text (`@`).
pub(crate) const STYLES: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd"/></numFmts>"#,
    r#"<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts>"#,
    r#"<fills count="1"><fill><patternFill patternType="none"/></fill></fills>"#,
    r#"<borders count="1"><border/></borders>"#,
    r#"<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#,
    r#"<cellXfs count="5"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#,
    r#"<xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>"#,
    r#"<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>"#,
    r#"<xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>"#,
    r#"<xf numFmtId="49" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>"#,
    r#"<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>"#,
    r#"</styleSheet>"#
);

/// Shared strings 0–5.
pub(crate) const STRINGS: [&str; 6] = ["Name", "Amount", "Date", "Apple", "Banana", "Cherry"];

/// A worksheet part with `rows` in its `<sheetData>` and `after` following it.
pub(crate) fn worksheet(rows: &str, after: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="{MAIN_NS}" xmlns:r="{REL_NS}"><dimension ref="A1:C5"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetData>{rows}</sheetData>{after}</worksheet>"#
    )
}

/// The rows of the default "Data" sheet: a bold header, three fruits with amounts and dates,
/// and a SUM formula with its cached result.
pub(crate) const DATA_ROWS: &str = concat!(
    r#"<row r="1" spans="1:3"><c r="A1" s="2" t="s"><v>0</v></c><c r="B1" s="2" t="s"><v>1</v></c><c r="C1" s="2" t="s"><v>2</v></c></row>"#,
    r#"<row r="2" spans="1:3"><c r="A2" t="s"><v>3</v></c><c r="B2"><v>3.5</v></c><c r="C2" s="1"><v>45322</v></c></row>"#,
    r#"<row r="3" spans="1:3" ht="20" customHeight="1"><c r="A3" t="s"><v>4</v></c><c r="B3"><v>2</v></c><c r="C3" s="3"><v>45000</v></c></row>"#,
    r#"<row r="4" spans="1:3"><c r="A4" t="s"><v>5</v></c><c r="B4"><v>10</v></c></row>"#,
    r#"<row r="5" spans="1:3"><c r="A5" t="inlineStr"><is><t>Total</t></is></c><c r="B5"><f>SUM(B2:B4)</f><v>15.5</v></c></row>"#,
);

/// A workbook package under construction.
#[derive(Debug, Clone)]
pub(crate) struct Book {
    sheets: Vec<(String, String, bool)>,
    parts: Vec<(String, String)>,
    calc_chain: bool,
    calc_pr: &'static str,
    defined_names: bool,
}

impl Book {
    pub(crate) fn new() -> Self {
        Self {
            sheets: Vec::new(),
            parts: Vec::new(),
            calc_chain: false,
            calc_pr: r#"<calcPr calcId="191029"/>"#,
            defined_names: false,
        }
    }

    /// The default two-sheet workbook: "Data" (values, dates, a formula) and "Notes".
    pub(crate) fn standard() -> Self {
        Self::new()
            .sheet("Data", &worksheet(DATA_ROWS, ""))
            .sheet(
                "Notes",
                &worksheet(
                    r#"<row r="1"><c r="A1" t="inlineStr"><is><t>keep me</t></is></c></row>"#,
                    "",
                ),
            )
            .calc_chain()
    }

    pub(crate) fn sheet(mut self, name: &str, xml: &str) -> Self {
        self.sheets.push((name.to_owned(), xml.to_owned(), false));
        self
    }

    pub(crate) fn hidden_sheet(mut self, name: &str, xml: &str) -> Self {
        self.sheets.push((name.to_owned(), xml.to_owned(), true));
        self
    }

    /// Adds a part (a chart, a table, a macro project) the workbook does not refer to.
    pub(crate) fn part(mut self, name: &str, content: &str) -> Self {
        self.parts.push((name.to_owned(), content.to_owned()));
        self
    }

    pub(crate) const fn calc_chain(mut self) -> Self {
        self.calc_chain = true;
        self
    }

    pub(crate) const fn calc_pr(mut self, calc_pr: &'static str) -> Self {
        self.calc_pr = calc_pr;
        self
    }

    pub(crate) const fn defined_names(mut self) -> Self {
        self.defined_names = true;
        self
    }

    fn entries(&self) -> Vec<(String, String)> {
        let mut types = String::from(concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
            r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
            r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#,
            r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#,
            r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#
        ));
        let mut sheets = String::new();
        let mut rels = String::new();
        let mut entries = Vec::new();
        for (index, (name, xml, hidden)) in self.sheets.iter().enumerate() {
            let number = index + 1;
            let state = if *hidden { r#" state="hidden""# } else { "" };
            let _ = write!(
                sheets,
                r#"<sheet name="{name}" sheetId="{number}"{state} r:id="rId{number}"/>"#
            );
            let _ = write!(
                rels,
                r#"<Relationship Id="rId{number}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{number}.xml"/>"#
            );
            let _ = write!(
                types,
                r#"<Override PartName="/xl/worksheets/sheet{number}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#
            );
            entries.push((format!("xl/worksheets/sheet{number}.xml"), xml.clone()));
        }
        rels.push_str(r#"<Relationship Id="rId100" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#);
        rels.push_str(r#"<Relationship Id="rId101" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#);
        if self.calc_chain {
            rels.push_str(r#"<Relationship Id="rId102" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain" Target="calcChain.xml"/>"#);
            types.push_str(r#"<Override PartName="/xl/calcChain.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/>"#);
            entries.push((
                "xl/calcChain.xml".into(),
                format!(r#"<calcChain xmlns="{MAIN_NS}"><c r="B5" i="1"/></calcChain>"#),
            ));
        }
        types.push_str("</Types>");
        let names = if self.defined_names {
            r#"<definedNames><definedName name="Fruit">Data!$A$2:$A$4</definedName></definedNames>"#
        } else {
            ""
        };
        let strings = STRINGS.iter().fold(String::new(), |mut out, text| {
            let _ = write!(out, "<si><t>{text}</t></si>");
            out
        });
        let mut all = vec![
            ("[Content_Types].xml".to_owned(), types),
            (
                "_rels/.rels".to_owned(),
                format!(
                    r#"<Relationships xmlns="{PKG_REL_NS}"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/workbook.xml".to_owned(),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="{MAIN_NS}" xmlns:r="{REL_NS}"><workbookPr/><bookViews><workbookView/></bookViews><sheets>{sheets}</sheets>{names}{}</workbook>"#,
                    self.calc_pr
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels".to_owned(),
                format!(r#"<Relationships xmlns="{PKG_REL_NS}">{rels}</Relationships>"#),
            ),
            ("xl/styles.xml".to_owned(), STYLES.to_owned()),
            (
                "xl/sharedStrings.xml".to_owned(),
                format!(r#"<sst xmlns="{MAIN_NS}" count="6" uniqueCount="6">{strings}</sst>"#),
            ),
        ];
        all.extend(entries);
        all.extend(self.parts.iter().cloned());
        all
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        zip_entries(&self.entries())
    }

    pub(crate) fn open(&self) -> Result<Workbook, WorkbookError> {
        Workbook::from_bytes(PathBuf::from("book.xlsx"), Arc::from(self.bytes()), None)
    }

    /// Writes the package to `dir/name` and returns the path.
    pub(crate) fn write(&self, dir: &Path, name: &str) -> Result<PathBuf, std::io::Error> {
        let path = dir.join(name);
        std::fs::write(&path, self.bytes())?;
        Ok(path)
    }
}

/// A ZIP file with `entries` (deflated).
pub(crate) fn zip_entries(entries: &[(String, String)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in entries {
        if writer.start_file(name.as_str(), options).is_ok() {
            let _ = writer.write_all(content.as_bytes());
        }
    }
    writer.finish().map_or_default(Cursor::into_inner)
}

/// The text of entry `name` in the package `bytes`, if it has one.
pub(crate) fn entry(bytes: &[u8], name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text)
}

/// The raw (compressed) bytes and CRC of entry `name`, to check it was copied unchanged.
pub(crate) fn raw_entry(bytes: &[u8], name: &str) -> Option<(u32, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let index = archive.index_for_name(name)?;
    let mut file = archive.by_index_raw(index).ok()?;
    let crc = file.crc32();
    let mut raw = Vec::new();
    file.read_to_end(&mut raw).ok()?;
    Some((crc, raw))
}

/// A minimal BIFF8 `.xls` file with one sheet "Legacy": A1 text, B1 a number, A2 TRUE,
/// B2 the formula `=1+2` with the stored result 3.
pub(crate) fn xls_bytes() -> Vec<u8> {
    fn record(out: &mut Vec<u8>, kind: u16, data: &[u8]) {
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&u16::try_from(data.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(data);
    }
    let bof = |kind: u16| [&0x0600u16.to_le_bytes()[..], &kind.to_le_bytes(), &[0; 12]].concat();
    let name = b"Legacy";
    let mut globals = Vec::new();
    record(&mut globals, 0x0809, &bof(0x0005));
    let bound_len = 4 + 6 + 2 + name.len();
    let eof_len = 4;
    let sheet_start = u32::try_from(globals.len() + bound_len + eof_len).unwrap_or(0);
    let bound = [
        &sheet_start.to_le_bytes()[..],
        &[0, 0],
        &[u8::try_from(name.len()).unwrap_or(0), 0],
        name,
    ]
    .concat();
    record(&mut globals, 0x0085, &bound);
    record(&mut globals, 0x000A, &[]);
    let mut sheet = Vec::new();
    record(&mut sheet, 0x0809, &bof(0x0010));
    let text = b"Hello";
    let label = [
        &[0, 0, 0, 0, 0, 0][..],
        &u16::try_from(text.len()).unwrap_or(0).to_le_bytes(),
        &[0],
        text,
    ]
    .concat();
    record(&mut sheet, 0x0204, &label);
    let number = [&[0, 0, 1, 0, 0, 0][..], &42.5f64.to_le_bytes()].concat();
    record(&mut sheet, 0x0203, &number);
    record(&mut sheet, 0x0205, &[1, 0, 0, 0, 0, 0, 1, 0]);
    // The parsed expression: the integers 1 and 2, then "add".
    let expression = [0x1E, 1, 0, 0x1E, 2, 0, 0x03];
    let formula = [
        &[1, 0, 1, 0, 0, 0][..],
        &3f64.to_le_bytes(),
        &[0; 6],
        &u16::try_from(expression.len()).unwrap_or(0).to_le_bytes(),
        &expression,
    ]
    .concat();
    record(&mut sheet, 0x0006, &formula);
    record(&mut sheet, 0x000A, &[]);
    globals.extend(sheet);
    let Ok(mut file) = cfb::CompoundFile::create(Cursor::new(Vec::new())) else {
        return Vec::new();
    };
    if let Ok(mut stream) = file.create_stream("/Workbook") {
        let _ = stream.write_all(&globals);
    }
    let _ = file.flush();
    file.into_inner().into_inner()
}
