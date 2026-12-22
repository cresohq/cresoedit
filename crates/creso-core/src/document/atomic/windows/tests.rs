use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use super::{BACKUP_ATTEMPTS, error_for, extended, replace_keeping_metadata, restore};

#[test]
fn paths_are_passed_in_their_extended_length_form() {
    assert_eq!(
        extended(Path::new(r"C:\Users\me\a b\ü.txt")).as_deref(),
        Some(r"\\?\C:\Users\me\a b\ü.txt")
    );
    assert_eq!(
        extended(Path::new(r"C:/Users/me/../x.txt")).as_deref(),
        Some(r"\\?\C:\Users\x.txt")
    );
    assert_eq!(
        extended(Path::new(r"\\server\share\x.txt")).as_deref(),
        Some(r"\\?\UNC\server\share\x.txt")
    );
    assert_eq!(
        extended(Path::new(r"\\?\C:\x.txt")).as_deref(),
        Some(r"\\?\C:\x.txt")
    );
}

#[test]
fn a_failed_replacement_moves_the_old_file_back() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("datei ü.txt");
    let backup = dir.path().join(".creso-tmp-backup");
    // As after `ERROR_UNABLE_TO_MOVE_REPLACEMENT_2`: the old file is only under the backup.
    fs::write(&backup, "old")?;
    restore(&path, &backup)?;
    assert_eq!(fs::read_to_string(&path)?, "old");
    assert!(!backup.exists());
    // The save's own backup next to a file still in place is only removed.
    fs::write(&backup, "")?;
    restore(&path, &backup)?;
    assert_eq!(fs::read_to_string(&path)?, "old");
    assert!(!backup.exists());
    Ok(())
}

/// Backup names `taken-0`, `taken-1`, … in `dir`.
fn names(dir: &Path) -> impl Fn(u32) -> PathBuf + '_ {
    move |attempt| dir.join(format!("taken-{attempt}"))
}

#[test]
fn a_backup_name_someone_else_uses_is_skipped_and_kept() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("datei.txt");
    let temp = dir.path().join(".creso-tmp-new");
    fs::write(&path, "old")?;
    fs::write(&temp, "new")?;
    fs::write(dir.path().join("taken-0"), "unrelated")?;
    replace_keeping_metadata(&temp, &path, names(dir.path()))?;
    assert_eq!(fs::read_to_string(&path)?, "new");
    assert_eq!(fs::read_to_string(dir.path().join("taken-0"))?, "unrelated");
    assert!(!dir.path().join("taken-1").exists());
    assert!(!temp.exists());
    Ok(())
}

#[test]
fn a_failed_replacement_keeps_the_file_and_unrelated_backups() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("datei.txt");
    fs::write(&path, "old")?;
    fs::write(dir.path().join("taken-0"), "unrelated")?;
    let missing = dir.path().join(".creso-tmp-missing");
    assert!(replace_keeping_metadata(&missing, &path, names(dir.path())).is_err());
    assert_eq!(fs::read_to_string(&path)?, "old");
    assert_eq!(fs::read_to_string(dir.path().join("taken-0"))?, "unrelated");
    // The save's own backup is gone again.
    assert!(!dir.path().join("taken-1").exists());
    Ok(())
}

#[test]
fn without_a_free_backup_name_nothing_changes() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("datei.txt");
    let temp = dir.path().join(".creso-tmp-new");
    fs::write(&path, "old")?;
    fs::write(&temp, "new")?;
    for attempt in 0..BACKUP_ATTEMPTS {
        fs::write(dir.path().join(format!("taken-{attempt}")), "unrelated")?;
    }
    assert!(replace_keeping_metadata(&temp, &path, names(dir.path())).is_err());
    assert_eq!(fs::read_to_string(&path)?, "old");
    assert_eq!(fs::read_to_string(&temp)?, "new");
    for attempt in 0..BACKUP_ATTEMPTS {
        let taken = dir.path().join(format!("taken-{attempt}"));
        assert_eq!(fs::read_to_string(taken)?, "unrelated");
    }
    Ok(())
}

#[test]
fn file_systems_without_replace_file_are_told_apart_from_other_failures() {
    for code in [1, 50, 87, 120] {
        assert_eq!(
            error_for(code).kind(),
            std::io::ErrorKind::Unsupported,
            "{code}"
        );
    }
    // `ERROR_UNABLE_TO_REMOVE_REPLACED` and `ERROR_UNABLE_TO_MOVE_REPLACEMENT(_2)`: the old or
    // the new file is in use or protected.
    for code in [1175, 1176, 1177] {
        assert_eq!(error_for(code).raw_os_error(), Some(5), "{code}");
    }
    // Sharing violations stay what they are, so a save still reports the file as locked.
    assert_eq!(error_for(32).raw_os_error(), Some(32));
}

#[test]
fn a_name_that_is_not_unicode_is_not_replaced_but_written_in_place() -> Result<(), Box<dyn Error>> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt as _;
    let dir = tempfile::tempdir()?;
    // An unpaired surrogate: valid for Windows, not Unicode text.
    let name = OsString::from_wide(&[u16::from(b'a'), 0xD800, u16::from(b'b')]);
    let path = dir.path().join(name);
    let temp = dir.path().join(".creso-tmp-new");
    fs::write(&path, "old")?;
    fs::write(&temp, "new")?;
    let err = replace_keeping_metadata(&temp, &path, names(dir.path()))
        .err()
        .ok_or("the save went through")?;
    assert_eq!(err.kind(), std::io::ErrorKind::Unsupported);
    assert_eq!(fs::read_to_string(&path)?, "old");
    assert!(!dir.path().join("taken-0").exists());

    super::super::replace_existing(&temp, &path, true)?;
    assert_eq!(fs::read_to_string(&path)?, "new");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn a_read_only_attribute_that_cannot_be_set_again_is_reported() {
    use super::super::read_only_again;
    use std::io::{Error, ErrorKind};
    assert!(read_only_again(Ok(()), Ok(())).is_ok());
    let lost = read_only_again(Ok(()), Err(Error::from(ErrorKind::PermissionDenied)));
    let lost = lost.err().map(|err| (err.kind(), err.to_string()));
    assert!(
        matches!(&lost, Some((ErrorKind::PermissionDenied, text)) if text.contains("read-only")),
        "{lost:?}"
    );
    // A failed save reports its own error, not the attribute.
    let failed = read_only_again(
        Err(Error::from_raw_os_error(32)),
        Err(Error::from(ErrorKind::PermissionDenied)),
    );
    assert_eq!(failed.err().and_then(|err| err.raw_os_error()), Some(32));
}
