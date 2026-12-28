//! Legacy `.xls` workbooks open read-only.

use std::path::PathBuf;
use std::sync::Arc;

use crate::{Format, LookToggle, Session, Workbook, WorkbookError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn opens_legacy_workbooks_read_only() -> TestResult {
    let bytes = super::fixture::xls_bytes();
    let workbook = Workbook::from_bytes(PathBuf::from("old.xls"), Arc::from(bytes), None)?;
    assert_eq!(workbook.format(), Format::Xls);
    assert_eq!(
        workbook.sheets().first().map(|sheet| sheet.name.as_str()),
        Some("Legacy")
    );
    assert!(
        workbook
            .read_only_reason()
            .is_some_and(|reason| reason.contains(".xls"))
    );
    let mut session = Session::new(workbook);
    let sheet = session.book().load_sheet(0)?;
    session.insert_sheet(0, sheet);
    let text = |row, column| {
        session
            .display(0, row, column)
            .map_or_default(|shown| shown.text)
    };
    assert_eq!(text(0, 0), "Hello");
    assert_eq!(text(0, 1), "42.5");
    assert_eq!(text(1, 0), "TRUE");
    // A formula shows its stored result in the grid and its text in the formula bar.
    assert_eq!(text(1, 1), "3");
    assert_eq!(session.info(0, 1, 1).input, "=1+2");
    assert_eq!(session.info(0, 0, 1).input, "42.5");
    assert!(session.set_cells(0, &[(0, 0, "x".into())]).is_err());
    assert!(
        session
            .toggle_look(0, 0..=0, 0..=0, LookToggle::Bold)
            .is_err()
    );
    assert!(session.save_job().is_err());
    assert!(!session.is_dirty());
    Ok(())
}

#[test]
fn rejects_broken_legacy_files() {
    let broken = Workbook::from_bytes(
        PathBuf::from("old.xls"),
        Arc::from(b"not ole".to_vec()),
        None,
    );
    assert!(broken.is_err());
}

#[test]
fn a_sheet_that_cannot_be_read_is_an_error() {
    let bytes = Arc::from(super::fixture::xls_bytes());
    assert!(matches!(
        crate::xls::load_sheet(bytes, "Missing", None),
        Err(WorkbookError::Legacy(_))
    ));
}
