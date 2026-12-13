use std::path::PathBuf;

use super::*;
use crate::ATOMIC_SAVE_TEMP_MARKER;

fn remote_file() -> PathBuf {
    creso_ssh::encode("never-connected.invalid", "/srv/app/main.rs")
}

#[test]
fn remote_saves_use_the_marker_watchers_skip() {
    assert_eq!(creso_ssh::fs::SAVE_TEMP_MARKER, ATOMIC_SAVE_TEMP_MARKER);
}

#[test]
fn opening_a_remote_file_without_a_connection_never_reads_locally() {
    let err = Document::from_file(DocumentId::new(1), remote_file()).err();
    let Some(CoreError::Io(io)) = err else {
        unreachable!("expected an I/O error, got {err:?}");
    };
    assert_eq!(io.kind(), std::io::ErrorKind::NotConnected);
    let image = creso_ssh::encode("never-connected.invalid", "/srv/logo.png");
    let err = Document::from_file(DocumentId::new(2), image).err();
    assert!(
        matches!(err, Some(CoreError::Io(ref io)) if io.kind() == std::io::ErrorKind::Unsupported),
        "{err:?}"
    );
}

#[test]
fn saving_a_remote_file_without_a_connection_fails_and_keeps_the_buffer() {
    let mut doc = Document::new_at_path(DocumentId::new(3), remote_file());
    doc.sync_content("unsaved work");
    let snapshot = doc.text_snapshot();
    let err = snapshot.save_to(
        &remote_file(),
        LineEnding::Lf,
        crate::encoding::TextEncoding::Utf8,
        ReadOnlyPolicy::Refuse,
    );
    assert!(
        matches!(err, Err(CoreError::Io(ref io)) if io.kind() == std::io::ErrorKind::NotConnected),
        "{err:?}"
    );
    assert!(doc.is_dirty());
    assert_eq!(doc.text(), "unsaved work");
}
