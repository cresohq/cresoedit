//! Tests for snapshot encoding and [`super::atomic_write_with`].

use std::error::Error;
use std::fs;
use std::path::Path;

use proptest::prelude::*;
use tempfile::tempdir;

use super::{DocumentTextSnapshot, atomic_write_with, write_crlf_chunk};
use crate::{CoreError, LineEnding, TextEncoding, UnrepresentableChar};

/// Names of leftover `.creso-tmp-` siblings in `dir`.
fn temp_siblings(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.contains(".creso-tmp-") {
            names.push(name);
        }
    }
    Ok(names)
}

#[test]
fn crlf_encoding_handles_leading_trailing_and_adjacent_newlines() -> std::io::Result<()> {
    let mut out = Vec::new();
    write_crlf_chunk("\na\n\nb\n", &mut out)?;
    assert_eq!(out, b"\r\na\r\n\r\nb\r\n");
    Ok(())
}

#[test]
fn failed_write_leaves_the_original_and_no_temp_file() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("keep.txt");
    fs::write(&path, "original")?;

    let result = atomic_write_with(&path, |file| {
        std::io::Write::write_all(file, b"partial")?;
        Err(std::io::Error::other("disk full"))
    });

    assert!(matches!(result, Err(CoreError::Io(_))));
    assert_eq!(fs::read_to_string(&path)?, "original");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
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
    )?;
    assert_eq!(fs::read(&path)?, b"a\r\nb\r\n");
    assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
    Ok(())
}

#[cfg(unix)]
mod unix {
    use std::error::Error;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::path::Path;

    use tempfile::tempdir;

    use super::temp_siblings;
    use crate::{
        CoreError, DocumentTextSnapshot, LineEnding, TextEncoding, atomic_write, atomic_write_with,
    };

    fn mode(path: &Path) -> Result<u32, Box<dyn Error>> {
        Ok(fs::metadata(path)?.permissions().mode() & 0o7777)
    }

    #[test]
    fn saving_keeps_the_permission_bits() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let script = dir.path().join("run.sh");
        fs::write(&script, "#!/bin/sh\n")?;
        fs::set_permissions(&script, Permissions::from_mode(0o755))?;
        let secret = dir.path().join("secret.txt");
        fs::write(&secret, "a")?;
        fs::set_permissions(&secret, Permissions::from_mode(0o600))?;

        DocumentTextSnapshot::from_normalized("#!/bin/sh\necho hi\n").save_to(
            &script,
            LineEnding::Lf,
            TextEncoding::Utf8,
        )?;
        atomic_write(&secret, b"b")?;

        assert_eq!(mode(&script)?, 0o755);
        assert_eq!(fs::read_to_string(&script)?, "#!/bin/sh\necho hi\n");
        assert_eq!(mode(&secret)?, 0o600);
        Ok(())
    }

    #[test]
    fn a_new_file_gets_the_default_permissions() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let reference = dir.path().join("reference.txt");
        fs::File::create(&reference)?;
        let path = dir.path().join("new.txt");

        atomic_write(&path, b"fresh")?;

        assert_eq!(fs::read_to_string(&path)?, "fresh");
        assert_eq!(mode(&path)?, mode(&reference)?);
        Ok(())
    }

    #[test]
    fn saving_through_a_symlink_replaces_the_target() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let real_dir = dir.path().join("real");
        fs::create_dir(&real_dir)?;
        let target = real_dir.join("tool.sh");
        fs::write(&target, "old")?;
        fs::set_permissions(&target, Permissions::from_mode(0o750))?;
        let link = dir.path().join("tool-link.sh");
        symlink("real/tool.sh", &link)?;

        atomic_write(&link, b"new")?;

        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert_eq!(fs::read_link(&link)?, Path::new("real/tool.sh"));
        assert_eq!(fs::read_to_string(&target)?, "new");
        assert_eq!(mode(&target)?, 0o750);
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
        assert_eq!(temp_siblings(&real_dir)?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn a_dangling_symlink_is_an_error_and_replaces_nothing() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let link = dir.path().join("broken.txt");
        symlink("missing.txt", &link)?;

        let result = atomic_write(&link, b"data");

        let Err(CoreError::DanglingSymlink { link: reported, .. }) = result else {
            return Err(format!("expected a dangling-symlink error, got {result:?}").into());
        };
        assert_eq!(reported, link);
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert!(!dir.path().join("missing.txt").exists());
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn failed_write_through_a_symlink_keeps_target_and_mode() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let target = dir.path().join("target.sh");
        fs::write(&target, "original")?;
        fs::set_permissions(&target, Permissions::from_mode(0o755))?;
        let link = dir.path().join("link.sh");
        symlink(&target, &link)?;

        let result = atomic_write_with(&link, |_| Err(std::io::Error::other("boom")));

        assert!(result.is_err());
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert_eq!(fs::read_to_string(&target)?, "original");
        assert_eq!(mode(&target)?, 0o755);
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
        Ok(())
    }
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
    )?;
    assert_eq!(fs::read(&path)?, b"\xFF\xFEc\0a\0f\0\xE9\0\r\0\n\0");
    Ok(())
}
