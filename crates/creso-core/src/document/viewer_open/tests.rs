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
    // Control characters look binary, but stay valid UTF-8 text when the split character ends.
    let mut bytes = vec![0x01; crate::encoding::SAMPLE_BYTES - 1];
    bytes.extend_from_slice("é".as_bytes());
    bytes.resize(2 * 1024 * 1024, b'a');
    std::fs::write(&path, &bytes)?;
    assert_eq!(
        super::read_local(&path, crate::OpenEncoding::Detect)?,
        bytes
    );
    Ok(())
}

#[test]
fn zero_filled_files_are_rejected_from_their_prefix_on_open_and_restore() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("big.bin");
    // Sparse: the file system stores no data, so the test stays small.
    std::fs::File::create(&path)?.set_len(16 * 1024 * 1024)?;
    for encoding in [
        crate::OpenEncoding::Detect,
        crate::OpenEncoding::Prefer(crate::TextEncoding::Utf8),
        crate::OpenEncoding::Prefer(crate::TextEncoding::Windows1252),
    ] {
        // Refused from the sample, before the rest of the file is read.
        assert!(matches!(
            super::read_local(&path, encoding),
            Err(crate::CoreError::Decode(crate::DecodeError::Binary))
        ));
    }
    // An explicit encoding is the user's choice and still reads the whole file.
    let exact = crate::OpenEncoding::Exact(crate::TextEncoding::Utf8);
    assert_eq!(super::read_local(&path, exact)?.len(), 16 * 1024 * 1024);
    // A small zero-filled file is read in full and refused by detection.
    let small = dir.path().join("small.bin");
    std::fs::File::create(&small)?.set_len(64 * 1024)?;
    assert!(matches!(
        Document::from_file(DocumentId::new(2), small),
        Err(crate::CoreError::Decode(crate::DecodeError::Binary))
    ));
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
