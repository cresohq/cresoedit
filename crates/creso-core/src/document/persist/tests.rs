//! Tests for snapshot encoding and saving.

use std::error::Error;
use std::fs;
use std::path::Path;

use proptest::prelude::*;
use tempfile::tempdir;

use super::{DocumentTextSnapshot, write_crlf_chunk};
use crate::{CoreError, LineEnding, ReadOnlyPolicy, TextEncoding, UnrepresentableChar};

/// Names of leftover temporary save files in `dir`.
fn temp_siblings(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.contains(crate::ATOMIC_SAVE_TEMP_MARKER) {
            names.push(name);
        }
    }
    Ok(names)
}

/// The editor offers to overwrite on exactly this error, so it must survive the way from the SDK.
#[test]
fn a_read_only_file_is_reported_as_such_and_saved_when_confirmed() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("locked.txt");
    fs::write(&path, "original")?;
    let mut permissions = fs::metadata(&path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions)?;
    if fs::OpenOptions::new().write(true).open(&path).is_ok() {
        // Root may write to it anyway.
        return Ok(());
    }
    let save = |policy| {
        DocumentTextSnapshot::from_normalized("new\n").save_to(
            &path,
            LineEnding::Lf,
            TextEncoding::Utf8,
            policy,
        )
    };
    let refused = save(ReadOnlyPolicy::Refuse);
    assert!(
        matches!(&refused, Err(CoreError::ReadOnly { path: reported }) if *reported == path),
        "{refused:?}"
    );
    assert_eq!(fs::read(&path)?, b"original");
    save(ReadOnlyPolicy::Overwrite)?;
    assert_eq!(fs::read(&path)?, b"new\n");
    assert!(fs::metadata(&path)?.permissions().readonly());
    Ok(())
}

#[test]
fn crlf_encoding_handles_leading_trailing_and_adjacent_newlines() -> std::io::Result<()> {
    let mut out = Vec::new();
    write_crlf_chunk("\na\n\nb\n", &mut out)?;
    assert_eq!(out, b"\r\na\r\n\r\nb\r\n");
    Ok(())
}

#[test]
fn snapshot_save_writes_encoded_text() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("crlf.txt");
    DocumentTextSnapshot::from_normalized("a\nb\n").save_to(
        &path,
        LineEnding::Crlf,
        TextEncoding::Utf8,
        ReadOnlyPolicy::Refuse,
    )?;
    assert_eq!(fs::read(&path)?, b"a\r\nb\r\n");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

proptest! {
    #[test]
    fn streamed_encoding_matches_string_encoding(text in "[^\r]{0,2048}") {
        let snapshot = DocumentTextSnapshot::from_normalized(&text);
        for ending in [LineEnding::Lf, LineEnding::Crlf] {
            let mut out = Vec::new();
            snapshot.write_encoded(ending, TextEncoding::Utf8, &mut out)?;
            let expected = ending.encode(&text);
            prop_assert_eq!(out.len(), snapshot.encoded_len(ending, TextEncoding::Utf8));
            prop_assert_eq!(String::from_utf8(out).ok(), Some(expected));
        }
    }

    #[test]
    fn streamed_encoding_matches_whole_file_encoding(text in "[^\r]{0,1024}") {
        let snapshot = DocumentTextSnapshot::from_normalized(&text);
        for encoding in crate::ENCODING_CHOICES {
            for ending in [LineEnding::Lf, LineEnding::Crlf] {
                let mut out = Vec::new();
                let streamed = snapshot.write_encoded(ending, encoding, &mut out);
                match encoding.encode_file(&ending.encode(&text)) {
                    Ok(expected) => {
                        prop_assert!(streamed.is_ok());
                        prop_assert_eq!(out.len(), snapshot.encoded_len(ending, encoding));
                        prop_assert_eq!(out, expected);
                    }
                    Err(expected) => {
                        let found = streamed.as_ref().err().and_then(UnrepresentableChar::from_io);
                        prop_assert_eq!(found, Some(expected));
                    }
                }
            }
        }
    }
}

#[test]
fn an_unrepresentable_character_stops_the_save_and_keeps_the_file() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("latin1.txt");
    fs::write(&path, b"caf\xE9\n")?;
    let result = DocumentTextSnapshot::from_normalized("café\n5 €\n").save_to(
        &path,
        LineEnding::Lf,
        TextEncoding::Iso8859_1,
        ReadOnlyPolicy::Refuse,
    );
    assert!(matches!(
        result,
        Err(CoreError::Unrepresentable(UnrepresentableChar {
            ch: '€',
            line: 2,
            ..
        }))
    ));
    assert_eq!(fs::read(&path)?, b"caf\xE9\n");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    DocumentTextSnapshot::from_normalized("café\n").save_to(
        &path,
        LineEnding::Crlf,
        TextEncoding::Utf16Le,
        ReadOnlyPolicy::Refuse,
    )?;
    assert_eq!(fs::read(&path)?, b"\xFF\xFEc\0a\0f\0\xE9\0\r\0\n\0");
    Ok(())
}

#[test]
fn snapshots_compare_by_text() {
    let one = DocumentTextSnapshot::from_normalized("fn main() {}\n");
    assert_eq!(one, one.clone());
    assert_eq!(one, DocumentTextSnapshot::from_normalized("fn main() {}\n"));
    assert_ne!(
        one,
        DocumentTextSnapshot::from_normalized("fn main() { }\n")
    );
}
