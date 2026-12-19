//! Tests for byte-for-byte Save As of viewer documents and the placeholder save guard (#369).

use std::error::Error;
use std::fs;

use tempfile::tempdir;

use super::{FileCopy, copy_file_contents};
use crate::{CoreError, Document, DocumentId, ReadOnlyPolicy};

/// Bytes that are not valid UTF-8 and contain NUL, CR, and LF, so any text round trip changes
/// them.
const PNG_LIKE: &[u8] = &[
    0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', 0x00, 0xFF, 0xFE, b'\r', b'\n', 0xC3,
];

#[test]
fn save_as_copies_the_original_bytes_to_a_new_file() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let source = dir.path().join("photo.png");
    let target = dir.path().join("copy.png");
    fs::write(&source, PNG_LIKE)?;

    let outcome = copy_file_contents(&source, &target, ReadOnlyPolicy::Refuse)?;

    assert_eq!(outcome, FileCopy::Copied);
    assert_eq!(fs::read(&target)?, PNG_LIKE);
    assert_eq!(fs::read(&source)?, PNG_LIKE);
    Ok(())
}

#[test]
fn save_as_replaces_an_existing_target_with_the_original_bytes() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let source = dir.path().join("photo.png");
    let target = dir.path().join("old.png");
    fs::write(&source, PNG_LIKE)?;
    fs::write(
        &target,
        b"previous contents that are longer than the source file",
    )?;

    copy_file_contents(&source, &target, ReadOnlyPolicy::Refuse)?;

    assert_eq!(fs::read(&target)?, PNG_LIKE);
    Ok(())
}

#[test]
fn same_path_save_as_keeps_the_file_intact() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let source = dir.path().join("photo.png");
    fs::write(&source, PNG_LIKE)?;
    let other_spelling = dir.path().join(".").join("photo.png");

    assert_eq!(
        copy_file_contents(&source, &source, ReadOnlyPolicy::Refuse)?,
        FileCopy::SameFile
    );
    assert_eq!(
        copy_file_contents(&source, &other_spelling, ReadOnlyPolicy::Refuse)?,
        FileCopy::SameFile
    );
    assert_eq!(fs::read(&source)?, PNG_LIKE);
    Ok(())
}

#[test]
fn a_missing_source_writes_nothing() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let target = dir.path().join("keep.png");
    fs::write(&target, b"keep")?;

    let result = copy_file_contents(
        &dir.path().join("gone.png"),
        &target,
        ReadOnlyPolicy::Refuse,
    );

    assert!(matches!(result, Err(CoreError::Io(_))));
    assert_eq!(fs::read(&target)?, b"keep");
    Ok(())
}

/// #369: the empty placeholder of an opened raster image must never reach a file, neither the
/// original (same-path Save As) nor a new one.
#[test]
fn raster_placeholder_text_is_never_written() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let source = dir.path().join("photo.png");
    fs::write(&source, PNG_LIKE)?;
    let doc = Document::from_image_file(DocumentId::new(1), source.clone())?;
    let target = dir.path().join("copy.png");

    for path in [&source, &target] {
        let result = doc.text_snapshot().save_to(
            path,
            doc.line_ending(),
            doc.encoding(),
            ReadOnlyPolicy::Refuse,
        );
        assert!(
            matches!(&result, Err(CoreError::Io(err)) if err.kind() == std::io::ErrorKind::InvalidInput),
            "{result:?}"
        );
    }

    assert_eq!(fs::read(&source)?, PNG_LIKE);
    assert!(!target.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn save_as_onto_a_hard_link_of_the_original_keeps_the_file_intact() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let source = dir.path().join("photo.png");
    let link = dir.path().join("link.png");
    fs::write(&source, PNG_LIKE)?;
    fs::hard_link(&source, &link)?;

    assert_eq!(
        copy_file_contents(&source, &link, ReadOnlyPolicy::Refuse)?,
        FileCopy::SameFile
    );
    assert_eq!(fs::read(&source)?, PNG_LIKE);
    Ok(())
}
