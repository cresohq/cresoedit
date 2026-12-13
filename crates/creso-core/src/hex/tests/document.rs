use super::{TestResult, write_file};
use crate::{CoreError, DecodeError, Document, DocumentId, FileKind};

#[test]
fn binary_files_open_as_hex_only_when_allowed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let binary = write_file(dir.path(), "blob", &[0, 1, 2, 0xFF])?;
    let id = DocumentId::new(1);
    let refused = Document::from_file_or_hex(id, binary.clone(), false);
    assert!(matches!(
        refused,
        Err(CoreError::Decode(DecodeError::Binary))
    ));
    let doc = Document::from_file_or_hex(id, binary, true)?;
    assert_eq!(doc.kind(), FileKind::Hex);
    assert!(doc.is_viewer_only() && doc.has_viewer_edits() && !doc.can_edit_text());
    assert_eq!(doc.byte_size(), 4);

    // Text and recognized formats are never taken over.
    let text = write_file(dir.path(), "notes.txt", b"hello")?;
    assert_eq!(
        Document::from_file_or_hex(id, text, true)?.kind(),
        FileKind::Text
    );
    let png = write_file(dir.path(), "shot.png", &[0x89, b'P', b'N', b'G', 0])?;
    assert_eq!(
        Document::from_file_or_hex(id, png, true)?.kind(),
        FileKind::Image
    );
    Ok(())
}

#[test]
fn hex_tabs_reload_and_rename_as_hex() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "notes.txt", b"plain text")?;
    let mut doc = Document::from_hex_file(DocumentId::new(2), path.clone())?;
    assert!(doc.is_hex());
    doc.set_viewer_dirty(true);
    assert!(doc.is_dirty());
    doc.set_viewer_dirty(false);
    let reloaded = Document::reload(doc.id(), path.clone(), doc.reload_spec())?;
    assert!(reloaded.is_hex());
    doc.rebind_path(dir.path().join("renamed.md"));
    assert!(doc.is_hex());

    let text = Document::from_file(DocumentId::new(3), path.clone())?;
    let again = Document::reload(text.id(), path, text.reload_spec())?;
    assert_eq!(again.kind(), FileKind::Text);
    Ok(())
}

#[test]
fn workbook_tabs_open_by_path_reload_and_rename_as_workbooks() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "budget.xlsx", b"PK\x03\x04 not read here")?;
    let mut doc = Document::from_workbook_file(DocumentId::new(4), path.clone())?;
    assert_eq!(doc.kind(), FileKind::Workbook);
    assert!(doc.is_workbook() && doc.is_viewer_only() && doc.has_viewer_edits());
    assert!(!doc.can_edit_text());
    doc.set_viewer_dirty(true);
    assert!(doc.is_dirty());
    doc.set_viewer_dirty(false);
    let reloaded = Document::reload(doc.id(), path, doc.reload_spec())?;
    assert!(reloaded.is_workbook());
    doc.rebind_path(dir.path().join("renamed.txt"));
    assert!(doc.is_workbook());
    assert!(Document::from_workbook_file(DocumentId::new(5), dir.path().to_owned()).is_err());
    Ok(())
}

#[test]
fn custom_editor_tabs_open_by_path_reload_and_rename_as_custom() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "data.grid", b"not read here")?;
    let mut doc = Document::from_custom_file(DocumentId::new(6), path.clone())?;
    assert_eq!(doc.kind(), FileKind::Custom);
    assert!(doc.is_custom() && doc.is_viewer_only() && doc.has_viewer_edits());
    assert!(!doc.can_edit_text());
    doc.set_viewer_dirty(true);
    assert!(doc.is_dirty());
    let reloaded = Document::reload(doc.id(), path, doc.reload_spec())?;
    assert!(reloaded.is_custom());
    doc.rebind_path(dir.path().join("renamed.txt"));
    assert!(doc.is_custom());
    assert!(Document::from_custom_file(DocumentId::new(7), dir.path().to_owned()).is_err());
    Ok(())
}
