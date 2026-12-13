//! Opening workbooks: sheets, values, dates, formulas, formatting, and what is not shown.

use std::path::PathBuf;
use std::sync::Arc;

use super::fixture::{Book, DATA_ROWS, worksheet};
use crate::{Session, Workbook, WorkbookError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn loaded(book: &Book) -> Result<Session, WorkbookError> {
    let workbook = book.open()?;
    let mut session = Session::new(workbook);
    for index in 0..session.book().sheets().len() {
        let sheet = session.book().load_sheet(index)?;
        session.insert_sheet(index, sheet);
    }
    Ok(session)
}

fn text(session: &Session, sheet: usize, cell: &str) -> String {
    let (row, column) = crate::cellref::parse_cell(cell).unwrap_or((u32::MAX, u32::MAX));
    session
        .display(sheet, row, column)
        .map_or_default(|shown| shown.text)
}

#[test]
fn lists_sheets_with_hidden_ones() -> TestResult {
    let book = Book::standard().hidden_sheet("Secret", &worksheet("", ""));
    let workbook = book.open()?;
    let names: Vec<(&str, bool)> = workbook
        .sheets()
        .iter()
        .map(|sheet| (sheet.name.as_str(), sheet.hidden))
        .collect();
    assert_eq!(names, [("Data", false), ("Notes", false), ("Secret", true)]);
    assert_eq!(workbook.read_only_reason(), None);
    assert_eq!(workbook.unsupported(), Vec::<String>::new());
    Ok(())
}

#[test]
fn shows_values_dates_formulas_and_bold() -> TestResult {
    let session = loaded(&Book::standard())?;
    assert_eq!(text(&session, 0, "A1"), "Name");
    assert_eq!(text(&session, 0, "A2"), "Apple");
    assert_eq!(text(&session, 0, "B2"), "3.5");
    assert_eq!(text(&session, 0, "C2"), "2024-01-31");
    assert_eq!(text(&session, 0, "C3"), "2023-03-15");
    assert_eq!(text(&session, 0, "A5"), "Total");
    assert_eq!(text(&session, 0, "B5"), "15.5");
    assert_eq!(text(&session, 1, "A1"), "keep me");
    let header = session.display(0, 0, 0).map_or_default(|shown| shown.look);
    assert!(header.bold && !header.formula);
    let total = session.display(0, 4, 1).map_or_default(|shown| shown.look);
    assert!(total.formula && total.number && !total.stale);
    assert_eq!(session.info(0, 4, 1).input, "=SUM(B2:B4)");
    assert_eq!(session.info(0, 1, 2).input, "2024-01-31");
    let sheet = session.sheet(0).ok_or("sheet")?;
    assert_eq!((sheet.row_count(), sheet.column_count()), (5, 3));
    Ok(())
}

#[test]
fn marks_results_stale_when_the_file_asks_for_recalculation() -> TestResult {
    let book = Book::standard().calc_pr(r#"<calcPr calcId="1" fullCalcOnLoad="1"/>"#);
    let session = loaded(&book)?;
    assert!(session.results_may_be_stale());
    let total = session.display(0, 4, 1).map_or_default(|shown| shown.look);
    assert!(total.stale);
    assert!(session.info(0, 4, 1).note.is_some());
    Ok(())
}

#[test]
fn lists_content_it_keeps_but_does_not_show() -> TestResult {
    let book = Book::standard()
        .part("xl/charts/chart1.xml", "<chartSpace/>")
        .part("xl/media/image1.png", "png")
        .part("xl/vbaProject.bin", "vba");
    let workbook = book.open()?;
    assert_eq!(
        workbook.unsupported(),
        ["charts", "images", "macros (never run)"]
    );
    let after = r#"<conditionalFormatting sqref="A1"><cfRule type="expression" priority="1"><formula>TRUE</formula></cfRule></conditionalFormatting><hyperlinks><hyperlink ref="A1" r:id="rId1"/></hyperlinks>"#;
    let sheet = Book::new()
        .sheet("S", &worksheet(DATA_ROWS, after))
        .open()?
        .load_sheet(0)?;
    assert_eq!(
        sheet.hidden_content(),
        ["conditional formatting", "hyperlinks"]
    );
    Ok(())
}

#[test]
fn names_kept_content_once_for_workbook_and_sheet() -> TestResult {
    let after = r#"<legacyDrawing r:id="rId1"/>"#;
    let workbook = Book::new()
        .sheet("S", &worksheet(DATA_ROWS, after))
        .part("xl/comments1.xml", "<comments/>")
        .part("xl/charts/chart1.xml", "<chartSpace/>")
        .open()?;
    let sheet = workbook.load_sheet(0)?;
    assert_eq!(sheet.hidden_content(), ["comments"]);
    assert_eq!(workbook.kept_unshown(Some(&sheet)), ["charts", "comments"]);
    assert_eq!(workbook.kept_unshown(None), ["charts", "comments"]);
    Ok(())
}

#[test]
fn strict_and_protected_workbooks_open_read_only() -> TestResult {
    let strict = r#"<worksheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main"><sheetData/></worksheet>"#;
    let mut book = Book::new().sheet("S", strict);
    let bytes = book.bytes();
    let workbook_xml = super::fixture::entry(&bytes, "xl/workbook.xml").ok_or("workbook")?;
    let strict_book = workbook_xml.replace(
        super::fixture::MAIN_NS,
        "http://purl.oclc.org/ooxml/spreadsheetml/main",
    );
    book = book.part("unused.xml", "<x/>");
    let mut entries: Vec<(String, String)> = Vec::new();
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "xl/_rels/workbook.xml.rels",
        "xl/styles.xml",
        "xl/sharedStrings.xml",
        "xl/worksheets/sheet1.xml",
    ] {
        entries.push((
            name.to_owned(),
            super::fixture::entry(&book.bytes(), name).ok_or("entry")?,
        ));
    }
    entries.push(("xl/workbook.xml".to_owned(), strict_book));
    let bytes = super::fixture::zip_entries(&entries);
    let workbook = Workbook::from_bytes(PathBuf::from("strict.xlsx"), Arc::from(bytes), None)?;
    assert!(
        workbook
            .read_only_reason()
            .is_some_and(|reason| reason.contains("Strict"))
    );
    let protected = worksheet(DATA_ROWS, r#"<sheetProtection sheet="1" objects="1"/>"#);
    let sheet = Book::new().sheet("S", &protected).open()?.load_sheet(0)?;
    assert!(
        sheet
            .read_only_reason()
            .is_some_and(|reason| reason.contains("protected"))
    );
    assert!(sheet.edit_blocker(1, 1).is_some());
    Ok(())
}

#[test]
fn rejects_encrypted_and_broken_files() {
    let encrypted = Workbook::from_bytes(
        PathBuf::from("a.xlsx"),
        Arc::from(vec![0xD0, 0xCF, 0x11, 0xE0, 0, 0]),
        None,
    );
    assert!(matches!(encrypted, Err(WorkbookError::Encrypted)));
    let broken = Workbook::from_bytes(
        PathBuf::from("a.xlsx"),
        Arc::from(b"PKnot a zip".to_vec()),
        None,
    );
    assert!(matches!(broken, Err(WorkbookError::Invalid(_))));
    let empty = super::fixture::zip_entries(&[("hello.txt".into(), "hi".into())]);
    assert!(Workbook::from_bytes(PathBuf::from("a.xlsx"), Arc::from(empty), None).is_err());
}

#[test]
fn reads_prefixed_sheets_and_missing_references() -> TestResult {
    let prefixed = format!(
        r#"<x:worksheet xmlns:x="{}"><x:sheetData><x:row><x:c t="inlineStr"><x:is><x:t>one</x:t></x:is></x:c><x:c><x:v>2</x:v></x:c></x:row></x:sheetData></x:worksheet>"#,
        super::fixture::MAIN_NS
    );
    let mut session = loaded(&Book::new().sheet("P", &prefixed))?;
    assert_eq!(text(&session, 0, "A1"), "one");
    assert_eq!(text(&session, 0, "B1"), "2");
    session.set_cells(0, &[(0, 2, "three".into())])?;
    let bytes = super::save::package(&session)?;
    let xml = super::fixture::entry(&bytes, "xl/worksheets/sheet1.xml").ok_or("sheet")?;
    assert!(
        xml.contains(
            r#"<x:c r="C1" t="inlineStr"><x:is><x:t xml:space="preserve">three</x:t></x:is></x:c>"#
        ),
        "{xml}"
    );
    Ok(())
}
