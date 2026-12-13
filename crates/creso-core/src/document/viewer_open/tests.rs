use std::path::{Path, PathBuf};

use crate::{Document, DocumentId, FileKind};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn large_binary_is_rejected_from_its_prefix_but_split_unicode_is_read() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "sample.bin", b"\x00\xFF\x00\xFF")?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)?
        .set_len(2 * 1024 * 1024)?;
    assert!(matches!(
        Document::from_file(DocumentId::new(1), path.clone()),
        Err(crate::CoreError::Decode(crate::DecodeError::Binary))
    ));
    let mut bytes = vec![0; crate::encoding::SAMPLE_BYTES - 1];
    bytes.extend_from_slice("é".as_bytes());
    bytes.resize(2 * 1024 * 1024, b'a');
    std::fs::write(&path, &bytes)?;
    assert_eq!(
        super::read_local(&path, crate::OpenEncoding::Detect)?,
        bytes
    );
    Ok(())
}

fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, std::io::Error> {
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[test]
fn text_tabs_reload_as_text() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "notes.txt", b"plain text")?;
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
