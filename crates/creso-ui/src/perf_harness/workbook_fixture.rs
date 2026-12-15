//! A minimal `.xlsx` package for the workbook scenarios.
#![expect(
    clippy::panic,
    reason = "test harness: a broken fixture must fail the scenario"
)]
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// Writes a workbook with one sheet "Data": a name, a number and a second number in each of
/// `rows` rows, after a header row.
#[expect(
    clippy::disallowed_methods,
    reason = "test setup in the sandbox before the workspace boots"
)]
pub(super) fn write_workbook(path: &Path, rows: usize) {
    let file = std::fs::File::create(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut zip = ZipWriter::new(file);
    let mut part = |name: &str, data: &str| {
        zip.start_file(name, SimpleFileOptions::default())
            .and_then(|()| zip.write_all(data.as_bytes()).map_err(Into::into))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    };
    part(
        "[Content_Types].xml",
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#,
    );
    part(
        "_rels/.rels",
        &format!(
            r#"<Relationships xmlns="{PKG}"><Relationship Id="r1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
        ),
    );
    part(
        "xl/workbook.xml",
        &format!(
            r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="Data" sheetId="1" r:id="r1"/></sheets></workbook>"#
        ),
    );
    part(
        "xl/_rels/workbook.xml.rels",
        &format!(
            r#"<Relationships xmlns="{PKG}"><Relationship Id="r1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="s" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#
        ),
    );
    part(
        "xl/styles.xml",
        &format!(
            r#"<styleSheet xmlns="{MAIN}"><fonts count="1"><font><name val="Calibri"/></font></fonts><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs></styleSheet>"#
        ),
    );
    let mut data = String::from(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>name</t></is></c><c r="B1" t="inlineStr"><is><t>value</t></is></c><c r="C1" t="inlineStr"><is><t>other</t></is></c></row>"#,
    );
    for row in 2..=rows + 1 {
        write!(
            data,
            r#"<row r="{row}"><c r="A{row}" t="inlineStr"><is><t>item {row}</t></is></c><c r="B{row}"><v>{row}</v></c><c r="C{row}"><v>{}</v></c></row>"#,
            row * 2
        )
        .unwrap_or_else(|e| panic!("{e}"));
    }
    part(
        "xl/worksheets/sheet1.xml",
        &format!(r#"<worksheet xmlns="{MAIN}"><sheetData>{data}</sheetData></worksheet>"#),
    );
    zip.finish()
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}
