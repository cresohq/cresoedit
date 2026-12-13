//! Cells that are never edited here, with the reason shown.

use super::fixture::{Book, worksheet};
use crate::{LookToggle, Session, WorkbookError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn session(sheet: &str, book: Book) -> Result<Session, WorkbookError> {
    let mut session = Session::new(book.sheet("S", sheet).open()?);
    let loaded = session.book().load_sheet(0)?;
    session.insert_sheet(0, loaded);
    Ok(session)
}

#[test]
fn refuses_cells_that_would_break_the_workbook() -> TestResult {
    let rows = concat!(
        r#"<row r="1"><c r="A1"><f t="shared" ref="A1:A3" si="0">B1*2</f><v>2</v></c><c r="B1"><v>1</v></c><c r="C1" cm="1"><f t="array" ref="C1:C2">SEQUENCE(2)</f><v>1</v></c></row>"#,
        r#"<row r="2"><c r="A2"><f t="shared" si="0"/><v>4</v></c><c r="C2"><v>2</v></c></row>"#,
        r#"<row r="4"><c r="A4" t="inlineStr"><is><t>Head</t></is></c></row>"#,
    );
    let after = r#"<mergeCells count="1"><mergeCell ref="D1:E2"/></mergeCells>"#;
    let mut session = session(&worksheet(rows, after), Book::new())?;
    let refused = |session: &mut Session, row, column| {
        session
            .set_cells(0, &[(row, column, "x".into())])
            .err()
            .map(|reason| reason.0)
    };
    assert!(refused(&mut session, 0, 0).is_some_and(|reason| reason.contains("share")));
    assert!(refused(&mut session, 1, 2).is_some_and(|reason| reason.contains("array")));
    assert!(refused(&mut session, 1, 4).is_some_and(|reason| reason.contains("D1")));
    assert_eq!(session.info(0, 1, 0).input, "=B1*2");
    assert!(session.info(0, 1, 0).note.is_some());
    let sheet = session.sheet(0).ok_or("sheet")?;
    assert_eq!(
        sheet.edit_blocker(0, 3),
        None,
        "the merge's first cell is editable"
    );
    assert_eq!(
        sheet.edit_blocker(1, 0),
        None,
        "a cell using a shared formula is editable"
    );
    assert!(
        session
            .set_cells(0, &[(3, 0, "Tail".into()), (0, 0, "y".into())])
            .is_err()
    );
    assert_eq!(
        session.display(0, 3, 0).map(|shown| shown.text).as_deref(),
        Some("Head"),
        "refused edits change nothing"
    );
    session.toggle_look(0, 0..=1, 0..=2, LookToggle::Bold)?;
    Ok(())
}

#[test]
fn refuses_table_column_names() -> TestResult {
    let rows = r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Id</t></is></c></row><row r="2"><c r="A2"><v>1</v></c></row>"#;
    let after = r#"<tableParts count="1"><tablePart r:id="rId1"/></tableParts>"#;
    let book = Book::new()
        .part(
            "xl/worksheets/_rels/sheet1.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#,
        )
        .part("xl/tables/table1.xml", r#"<table xmlns="x" id="1" name="T" displayName="T" ref="A1:A2"/>"#);
    let mut session = session(&worksheet(rows, after), book)?;
    assert!(
        session
            .set_cells(0, &[(0, 0, "Key".into())])
            .is_err_and(|reason| reason.0.contains("table"))
    );
    assert!(session.set_cells(0, &[(1, 0, "7".into())])?);
    Ok(())
}
