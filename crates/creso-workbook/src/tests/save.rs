//! Saving: edits are written, everything else survives byte for byte, and failed saves change
//! nothing on disk.

use super::fixture::{Book, entry, raw_entry};
use crate::{LookToggle, SaveTarget, Session, Workbook, WorkbookError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The package a save of `session` would write.
pub(super) fn package(session: &Session) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(session.save_job()?.build()?)
}

fn load_all(session: &mut Session) -> Result<(), WorkbookError> {
    for index in 0..session.book().sheets().len() {
        let sheet = session.book().load_sheet(index)?;
        session.insert_sheet(index, sheet);
    }
    Ok(())
}

fn open_path(path: &std::path::Path) -> Result<Session, WorkbookError> {
    let mut session = Session::new(Workbook::open(path)?);
    load_all(&mut session)?;
    Ok(session)
}

fn shown(session: &Session, sheet: usize, row: u32, column: u32) -> String {
    session
        .display(sheet, row, column)
        .map_or_default(|shown| shown.text)
}

#[test]
fn edits_round_trip_and_keep_everything_else() -> TestResult {
    let dir = tempfile::tempdir()?;
    let book = Book::standard().part("xl/charts/chart1.xml", "<chartSpace>chart</chartSpace>");
    let path = book.write(dir.path(), "book.xlsx")?;
    let original = std::fs::read(&path)?;
    let mut session = open_path(&path)?;
    assert!(session.set_cells(
        0,
        &[
            (1, 1, "99".into()),
            (5, 0, "'=not a formula".into()),
            (5, 1, "=B2*2".into())
        ]
    )?);
    assert!(session.is_dirty());
    let job = session.save_job()?;
    let saved = job.run(&SaveTarget::InPlace { overwrite: false })?;
    session.finish_save(&saved);
    assert!(!session.is_dirty());
    let bytes = std::fs::read(&path)?;
    for untouched in [
        "xl/worksheets/sheet2.xml",
        "xl/charts/chart1.xml",
        "xl/sharedStrings.xml",
        "xl/styles.xml",
    ] {
        assert_eq!(
            raw_entry(&bytes, untouched),
            raw_entry(&original, untouched),
            "{untouched}"
        );
    }
    assert_eq!(entry(&bytes, "xl/calcChain.xml"), None);
    let types = entry(&bytes, "[Content_Types].xml").ok_or("types")?;
    assert!(!types.contains("calcChain"));
    let rels = entry(&bytes, "xl/_rels/workbook.xml.rels").ok_or("rels")?;
    assert!(!rels.contains("calcChain") && rels.contains("styles.xml"));
    let workbook = entry(&bytes, "xl/workbook.xml").ok_or("workbook")?;
    assert!(
        workbook.contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#),
        "{workbook}"
    );
    let sheet = entry(&bytes, "xl/worksheets/sheet1.xml").ok_or("sheet")?;
    let original_sheet = entry(&original, "xl/worksheets/sheet1.xml").ok_or("sheet")?;
    for row in ["<row r=\"1\" spans", "<row r=\"3\" spans=\"1:3\" ht=\"20\""] {
        let start = original_sheet.find(row).ok_or("row")?;
        let end = start
            + original_sheet
                .get(start..)
                .and_then(|rest| rest.find("</row>"))
                .ok_or("row end")?;
        assert!(
            sheet.contains(original_sheet.get(start..end).ok_or("row text")?),
            "row {row} not kept"
        );
    }
    assert!(sheet.contains(r#"<c r="B5"><f>SUM(B2:B4)</f><v>15.5</v></c>"#));
    assert!(sheet.contains(r#"<dimension ref="A1:C6"/>"#), "{sheet}");
    let reopened = open_path(&path)?;
    assert_eq!(shown(&reopened, 0, 1, 1), "99");
    assert_eq!(shown(&reopened, 0, 5, 0), "=not a formula");
    assert_eq!(reopened.info(0, 5, 0).input, "'=not a formula");
    assert_eq!(reopened.info(0, 5, 1).input, "=B2*2");
    assert_eq!(shown(&reopened, 0, 1, 2), "2024-01-31");
    assert_eq!(shown(&reopened, 1, 0, 0), "keep me");
    assert!(reopened.results_may_be_stale());
    assert_eq!(reopened.book().unsupported(), ["charts"]);
    Ok(())
}

#[test]
fn formatting_round_trips_and_appends_styles() -> TestResult {
    let mut session = Session::new(Book::standard().open()?);
    load_all(&mut session)?;
    session.toggle_look(0, 1..=1, 0..=1, LookToggle::Bold)?;
    session.toggle_look(0, 1..=1, 0..=0, LookToggle::Italic)?;
    session.toggle_look(0, 0..=0, 0..=0, LookToggle::Bold)?;
    let bytes = package(&session)?;
    let styles = entry(&bytes, "xl/styles.xml").ok_or("styles")?;
    assert!(
        styles.starts_with(
            super::fixture::STYLES
                .split("<fonts")
                .next()
                .ok_or("head")?
        )
    );
    assert!(
        styles.contains(r#"<fonts count="5">"#) && styles.contains(r#"<cellXfs count="8">"#),
        "{styles}"
    );
    let mut reopened = Session::new(Workbook::from_bytes("b.xlsx".into(), bytes.into(), None)?);
    load_all(&mut reopened)?;
    let look = |row, column| {
        reopened
            .display(0, row, column)
            .map_or_default(|shown| shown.look)
    };
    assert!(look(1, 0).bold && look(1, 0).italic);
    assert!(look(1, 1).bold && !look(1, 1).italic);
    assert!(!look(0, 0).bold);
    assert_eq!(shown(&reopened, 0, 1, 1), "3.5");
    assert!(!reopened.results_may_be_stale());
    Ok(())
}

#[test]
fn typed_dates_get_a_date_format() -> TestResult {
    let mut session = Session::new(Book::standard().open()?);
    load_all(&mut session)?;
    session.set_cells(
        0,
        &[
            (3, 2, "2025-06-01".into()),
            (1, 2, "2025-07-04 09:15".into()),
        ],
    )?;
    assert_eq!(shown(&session, 0, 3, 2), "2025-06-01");
    assert_eq!(shown(&session, 0, 1, 2), "2025-07-04 09:15");
    let bytes = package(&session)?;
    let mut reopened = Session::new(Workbook::from_bytes("b.xlsx".into(), bytes.into(), None)?);
    load_all(&mut reopened)?;
    assert_eq!(shown(&reopened, 0, 3, 2), "2025-06-01");
    Ok(())
}

#[test]
fn undo_and_redo_follow_the_saved_state() -> TestResult {
    let mut session = Session::new(Book::standard().open()?);
    load_all(&mut session)?;
    session.set_cells(0, &[(1, 0, "Apricot".into())])?;
    session.set_cells(0, &[(1, 0, String::new())])?;
    assert_eq!(shown(&session, 0, 1, 0), "");
    assert_eq!(session.undo(), Some(0));
    assert_eq!(shown(&session, 0, 1, 0), "Apricot");
    assert_eq!(session.undo(), Some(0));
    assert_eq!(shown(&session, 0, 1, 0), "Apple");
    assert!(!session.is_dirty() && session.undo().is_none());
    assert_eq!(session.redo(), Some(0));
    assert!(session.is_dirty());
    assert_eq!(session.history_position(), 1);
    session.note_save_boundary(None);
    assert!(!session.is_dirty());
    assert!(session.results_may_be_stale());
    assert_eq!(session.redo(), Some(0));
    assert!(session.is_dirty());
    assert_eq!(session.undo(), Some(0));
    assert!(!session.is_dirty());
    assert!(
        !session.set_cells(0, &[(1, 0, "Apricot".into())])?,
        "same value is no edit"
    );
    Ok(())
}

#[test]
fn failed_saves_change_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = Book::standard().write(dir.path(), "book.xlsx")?;
    let original = std::fs::read(&path)?;
    let mut session = open_path(&path)?;
    session.set_cells(0, &[(1, 1, "1".into())])?;
    let missing = dir.path().join("missing").join("copy.xlsx");
    assert!(
        session
            .save_job()?
            .run(&SaveTarget::SaveAs {
                path: missing.clone(),
                overwrite: false
            })
            .is_err()
    );
    assert!(!missing.exists());
    std::fs::write(&path, b"changed by another program")?;
    let conflict = session
        .save_job()?
        .run(&SaveTarget::InPlace { overwrite: false });
    assert!(matches!(conflict, Err(WorkbookError::Conflict)));
    assert_eq!(std::fs::read(&path)?, b"changed by another program");
    std::fs::write(&path, &original)?;
    let copy = dir.path().join("copy.xlsx");
    let saved = session.save_job()?.run(&SaveTarget::SaveAs {
        path: copy.clone(),
        overwrite: false,
    })?;
    session.finish_save(&saved);
    assert_eq!(session.path(), &copy);
    assert_eq!(std::fs::read(&path)?, original);
    assert_eq!(shown(&open_path(&copy)?, 0, 1, 1), "1");
    let unconfirmed = SaveTarget::SaveAs {
        path: path.clone(),
        overwrite: false,
    };
    assert!(matches!(
        session.save_job()?.run(&unconfirmed),
        Err(WorkbookError::Exists(_))
    ));
    assert_eq!(std::fs::read(&path)?, original);
    let confirmed = SaveTarget::SaveAs {
        path: path.clone(),
        overwrite: true,
    };
    session.save_job()?.run(&confirmed)?;
    assert_eq!(shown(&open_path(&path)?, 0, 1, 1), "1");
    Ok(())
}

#[test]
fn read_only_files_are_not_replaced() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = Book::standard().write(dir.path(), "book.xlsx")?;
    let mut session = open_path(&path)?;
    session.set_cells(0, &[(1, 1, "1".into())])?;
    let mut permissions = std::fs::metadata(&path)?.permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions.clone())?;
    let result = session
        .save_job()?
        .run(&SaveTarget::InPlace { overwrite: false });
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "restores the temp file for cleanup"
    )]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions)?;
    assert!(matches!(result, Err(WorkbookError::Save(_))), "{result:?}");
    Ok(())
}

#[test]
fn rewritten_rows_name_every_cell_and_keep_escaped_text() -> TestResult {
    let rows = r#"<row r="1"><c><v>1</v></c><c><v>2</v></c><c><v>3</v></c></row>"#;
    let book = Book::new().sheet("Plain", &super::fixture::worksheet(rows, ""));
    let mut session = Session::new(book.open()?);
    load_all(&mut session)?;
    session.set_cells(
        0,
        &[(0, 1, String::new()), (1, 0, "'id_x0041_\u{1}".into())],
    )?;
    let mut saved = Session::new(Workbook::from_bytes(
        "saved.xlsx".into(),
        package(&session)?.into(),
        None,
    )?);
    load_all(&mut saved)?;
    assert_eq!(shown(&saved, 0, 0, 0), "1");
    assert_eq!(shown(&saved, 0, 0, 1), "");
    assert_eq!(shown(&saved, 0, 0, 2), "3");
    assert_eq!(shown(&saved, 0, 1, 0), "id_x0041_\u{1}");
    Ok(())
}

#[test]
fn stale_results_follow_the_file_on_disk() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = Book::standard().write(dir.path(), "book.xlsx")?;
    let mut session = open_path(&path)?;
    assert!(!session.results_may_be_stale());
    // Formatting alone keeps formula results valid.
    session.toggle_look(0, 1..=1, 0..=0, LookToggle::Bold)?;
    assert!(!session.has_unsaved_value_edits() && !session.results_may_be_stale());
    assert!(session.set_cells(0, &[(1, 1, "99".into())])?);
    assert!(session.has_unsaved_value_edits() && session.results_may_be_stale());
    // Undoing back to the opened values: nothing is stale.
    session.undo();
    assert!(!session.has_unsaved_value_edits() && !session.results_may_be_stale());
    session.redo();
    let saved = session
        .save_job()?
        .run(&SaveTarget::InPlace { overwrite: false })?;
    session.finish_save(&saved);
    // Saved, but the file's cached results wait for Excel to recalculate them.
    assert!(!session.has_unsaved_value_edits() && session.results_may_be_stale());
    // Undoing past the save changes values against the file again.
    session.undo();
    assert!(session.has_unsaved_value_edits());
    Ok(())
}
