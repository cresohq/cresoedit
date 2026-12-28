//! Sorting, inserting rows, and filtering.

use super::fixture::{Book, DATA_ROWS, entry, worksheet};
use crate::{Session, Workbook, WorkbookError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLAIN_ROWS: &str = concat!(
    r#"<row r="1"><c r="A1" s="2" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>"#,
    r#"<row r="2" ht="30" customHeight="1"><c r="A2" t="s"><v>5</v></c><c r="B2"><v>3</v></c></row>"#,
    r#"<row r="3"><c r="A3" t="s"><v>3</v></c><c r="B3"><v>1</v></c></row>"#,
    r#"<row r="4"><c r="A4" t="s"><v>4</v></c></row>"#,
    r#"<row r="5"><c r="A5" t="inlineStr"><is><t>apricot</t></is></c><c r="B5"><v>2</v></c></row>"#,
);

fn session(book: &Book) -> Result<Session, WorkbookError> {
    let mut session = Session::new(book.open()?);
    for index in 0..session.book().sheets().len() {
        let sheet = session.book().load_sheet(index)?;
        session.insert_sheet(index, sheet);
    }
    Ok(session)
}

fn column(session: &Session, column: u32, rows: std::ops::Range<u32>) -> Vec<String> {
    rows.map(|row| {
        session
            .display(0, row, column)
            .map_or_default(|shown| shown.text)
    })
    .collect()
}

#[test]
fn sorts_rows_with_their_attributes_and_round_trips() -> TestResult {
    let book = Book::new().sheet("Plain", &worksheet(PLAIN_ROWS, ""));
    let mut session = session(&book)?;
    session.sort_rows(0, 1..=4, 0, false, false)?;
    assert_eq!(
        column(&session, 0, 0..5),
        ["Name", "Apple", "apricot", "Banana", "Cherry"]
    );
    assert_eq!(column(&session, 1, 1..5), ["1", "2", "", "3"]);
    session.sort_rows(0, 1..=4, 1, true, false)?;
    assert_eq!(column(&session, 1, 1..5), ["3", "2", "1", ""]);
    let bytes = session.save_job()?.build()?;
    let xml = entry(&bytes, "xl/worksheets/sheet1.xml").ok_or("sheet")?;
    assert!(xml.contains(r#"<row r="2" ht="30" customHeight="1"><c r="A2" t="s"><v>5</v></c><c r="B2"><v>3</v></c></row>"#), "{xml}");
    assert!(xml.contains(r#"<row r="3"><c r="A3" t="inlineStr"><is><t>apricot</t></is></c><c r="B3"><v>2</v></c></row>"#), "{xml}");
    let mut reopened = Session::new(Workbook::from_bytes("b.xlsx".into(), bytes.into(), None)?);
    let sheet = reopened.book().load_sheet(0)?;
    reopened.insert_sheet(0, sheet);
    assert_eq!(
        column(&reopened, 0, 0..5),
        ["Name", "Cherry", "apricot", "Apple", "Banana"]
    );
    assert_eq!(reopened.undo(), None);
    session.undo();
    session.undo();
    assert_eq!(
        column(&session, 0, 0..5),
        ["Name", "Cherry", "Apple", "Banana", "apricot"]
    );
    Ok(())
}

#[test]
fn refuses_to_move_rows_that_something_refers_to() -> TestResult {
    let mut with_formula = session(&Book::standard())?;
    let refused = with_formula.sort_rows(0, 1..=3, 1, false, false);
    assert!(refused.is_err_and(|reason| reason.0.contains("formulas")));
    let standard = session(&Book::standard())?;
    assert!(standard.formula_check(1).run()?, "Data has a formula");
    assert!(!standard.formula_check(0).run()?, "Notes has none");
    let unloaded = Session::new(Book::standard().open()?);
    assert!(unloaded.formula_check(1).run()?, "read from the file");
    let mut other_sheet = session(&Book::standard())?;
    assert!(
        other_sheet
            .sort_rows(1, 0..=0, 0, false, true)
            .is_err_and(|reason| reason.0.contains("other sheets"))
    );
    let merged = worksheet(
        PLAIN_ROWS,
        r#"<mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells>"#,
    );
    let mut merged_session = session(&Book::new().sheet("M", &merged))?;
    assert!(
        merged_session
            .insert_row(0, 1, false)
            .is_err_and(|reason| reason.0.contains("merged cells"))
    );
    let plain = worksheet(PLAIN_ROWS, "");
    let mut charted = session(
        &Book::new()
            .sheet("C", &plain)
            .part("xl/charts/chart1.xml", "<c/>"),
    )?;
    assert!(charted.sort_rows(0, 1..=4, 0, false, false).is_err());
    let mut named = session(&Book::new().sheet("N", &plain).defined_names())?;
    assert!(named.sort_rows(0, 1..=4, 0, false, false).is_err());
    assert!(!named.is_dirty());
    Ok(())
}

#[test]
fn inserts_rows_and_shifts_the_rest() -> TestResult {
    let mut session = session(&Book::new().sheet("Plain", &worksheet(PLAIN_ROWS, "")))?;
    assert!(session.insert_row(0, 2, false)?);
    assert_eq!(
        column(&session, 0, 0..6),
        ["Name", "Cherry", "", "Apple", "Banana", "apricot"]
    );
    assert!(
        !session.insert_row(0, 50, false)?,
        "nothing below row 50 moves"
    );
    session.undo();
    assert_eq!(
        column(&session, 0, 0..6),
        ["Name", "Cherry", "Apple", "Banana", "apricot", ""]
    );
    assert!(!session.is_dirty());
    session.redo();
    assert_eq!(
        column(&session, 0, 0..6),
        ["Name", "Cherry", "", "Apple", "Banana", "apricot"]
    );
    session.set_cells(0, &[(2, 0, "Date".into())])?;
    let bytes = session.save_job()?.build()?;
    let xml = entry(&bytes, "xl/worksheets/sheet1.xml").ok_or("sheet")?;
    assert!(
        xml.contains(r#"<row r="4"><c r="A4" t="s"><v>3</v></c><c r="B4"><v>1</v></c></row>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<row r="3"><c r="A3" t="inlineStr">"#),
        "{xml}"
    );
    Ok(())
}

#[test]
fn filters_rows_without_dropping_hidden_ones() -> TestResult {
    let mut session = session(&Book::standard())?;
    let reader = session.reader(0).ok_or("reader")?;
    assert_eq!(reader.filter_rows("AN"), [2]);
    assert_eq!(reader.filter_rows("a"), [0, 1, 2, 4]);
    assert_eq!(reader.filter_rows("2024"), [1]);
    assert_eq!(reader.filter_rows("zzz"), Vec::<u32>::new());
    session.set_cells(0, &[(2, 1, "4".into())])?;
    let bytes = session.save_job()?.build()?;
    let xml = entry(&bytes, "xl/worksheets/sheet1.xml").ok_or("sheet")?;
    let original = worksheet(DATA_ROWS, "");
    for row in [
        "<row r=\"1\"",
        "<row r=\"2\"",
        "<row r=\"4\"",
        "<row r=\"5\"",
    ] {
        let start = original.find(row).ok_or("row")?;
        let end = start
            + original
                .get(start..)
                .and_then(|rest| rest.find("</row>"))
                .ok_or("end")?;
        assert!(
            xml.contains(original.get(start..end).ok_or("text")?),
            "hidden row {row} kept"
        );
    }
    Ok(())
}
