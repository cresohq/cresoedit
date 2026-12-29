use std::io;

use super::{keep_copy, rename, replace};

#[test]
fn a_folder_is_renamed_and_a_missing_one_reported() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (from, to) = (dir.path().join("neu"), dir.path().join("fertig"));
    std::fs::create_dir(&from)?;
    std::fs::write(from.join("programm"), "x")?;
    rename(&from, &to)?;
    assert_eq!(std::fs::read(to.join("programm"))?, b"x");
    let missing = rename(&from, &to).map_err(|err| err.kind());
    assert_eq!(missing, Err(io::ErrorKind::NotFound));
    Ok(())
}

/// A virus scanner opens freshly written programs: their folder cannot be renamed until it is done.
#[cfg(windows)]
#[test]
fn a_folder_with_a_file_open_for_a_moment_is_renamed() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (from, to) = (dir.path().join("neu"), dir.path().join("fertig"));
    std::fs::create_dir(&from)?;
    std::fs::write(from.join("programm.exe"), "x")?;
    let scan = std::fs::File::open(from.join("programm.exe"))?;
    let done = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(scan);
    });
    let renamed = rename(&from, &to);
    assert!(done.join().is_ok());
    renamed?;
    assert!(to.join("programm.exe").exists());
    Ok(())
}

#[test]
fn replacing_a_file_leaves_no_other_file_and_needs_the_folder() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.json");
    replace(&path, b"first, longer")?;
    replace(&path, b"second")?;
    assert_eq!(std::fs::read(&path)?, b"second");
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only the user can read it");
    }

    let missing = replace(&dir.path().join("gone/state.json"), b"x");
    assert_eq!(
        missing.map_err(|err| err.kind()),
        Err(io::ErrorKind::NotFound)
    );
    assert!(!dir.path().join("gone").exists());
    Ok(())
}

#[test]
fn a_failed_replace_leaves_the_target_and_no_temp_file() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    // A file cannot be renamed over a folder.
    let path = dir.path().join("state.json");
    std::fs::create_dir(&path)?;
    std::fs::write(path.join("keep"), "data")?;
    assert!(replace(&path, b"new").is_err());
    assert_eq!(std::fs::read(path.join("keep"))?, b"data");
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn copies_of_a_damaged_file_keep_every_byte_and_each_other() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("session.toml");
    let first = keep_copy(&path, "recovery-", ".toml", b"\xFF\0one")?;
    let second = keep_copy(&path, "recovery-", ".toml", b"two")?;
    assert_ne!(first, second);
    assert_eq!(std::fs::read(&first)?, b"\xFF\0one");
    assert_eq!(std::fs::read(&second)?, b"two");
    for copy in [&first, &second] {
        assert_eq!(copy.parent(), Some(dir.path()));
        let name = copy.file_name().unwrap_or_default().to_string_lossy();
        assert!(name.starts_with("recovery-"), "{name}");
        assert!(name.ends_with(".toml"), "{name}");
    }
    assert!(!path.exists(), "the file itself is left to the caller");
    Ok(())
}
