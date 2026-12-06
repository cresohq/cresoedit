use super::*;

#[test]
fn generations_mark_older_queued_renders_stale() {
    let generation = RenderGeneration::default();
    let first = generation.current();
    assert!(!generation.is_stale(first));
    let second = generation.bump();
    assert!(generation.is_stale(first));
    assert!(!generation.is_stale(second));
    let shared = generation.clone();
    let third = shared.bump();
    assert_eq!(generation.current(), third);
    assert!(generation.is_stale(second));
}

#[test]
fn output_size_rounds_and_follows_rotation() {
    let letter = PageSize {
        width: 612.0,
        height: 792.0,
    };
    assert_eq!(
        render_output_size(letter, PageRotation::None, 2.0),
        (1224, 1584)
    );
    assert_eq!(
        render_output_size(letter, PageRotation::CounterClockwise, 0.5),
        (396, 306)
    );
    assert_eq!(
        render_output_size(letter, PageRotation::None, 0.0001),
        (1, 1)
    );
}

#[test]
fn snapshots_record_a_fingerprint_and_refuse_empty_files() -> Result<(), ExtensionError> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("a.pdf");
    let snapshot = dir.path().join("snapshot");
    std::fs::write(&source, b"%PDF-1.4")?;
    let fingerprint = copy_snapshot(&source, &snapshot)?;
    assert_eq!(std::fs::read(&snapshot)?, b"%PDF-1.4");
    assert_eq!(fingerprint, Fingerprint::of(&source)?);
    std::fs::write(&source, b"%PDF-1.7 changed")?;
    assert_ne!(fingerprint, Fingerprint::of(&source)?);
    std::fs::write(&source, b"")?;
    assert!(copy_snapshot(&source, &snapshot).is_err());
    Ok(())
}

#[test]
fn archives_are_extracted_only_on_first_use() -> Result<(), ExtensionError> {
    let dir = tempfile::tempdir()?;
    let tool = PagedDocumentTool::from_archive(dir.path().join("missing.zip"), "a.b".into());
    // Creating the tool reads nothing; the first use reports the missing package.
    assert!(tool.executable().is_err());
    let binary = PagedDocumentTool::from_binary(b"#!/bin/sh\n".to_vec());
    let first = binary.executable()?;
    let shared = binary.clone();
    let second = shared.executable()?;
    drop(binary);
    assert!(Arc::ptr_eq(&first, &second));
    Ok(())
}
