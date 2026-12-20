use std::error::Error;
use std::fs;

use super::LibraryCopy;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn writes_the_library_once_and_reuses_it() -> TestResult {
    let dir = tempfile::tempdir()?;
    let first = LibraryCopy::open(dir.path(), b"library one")?;
    let path = first.path().to_owned();
    assert_eq!(fs::read(&path)?, b"library one");
    drop(first);
    let modified = fs::metadata(&path)?.modified()?;
    let second = LibraryCopy::open(dir.path(), b"library one")?;
    assert_eq!(second.path(), path);
    assert_eq!(fs::metadata(&path)?.modified()?, modified);
    // No staging files are left behind.
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn replaces_a_changed_copy() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = LibraryCopy::open(dir.path(), b"library one")?
        .path()
        .to_owned();
    fs::write(&path, b"library 0ne")?;
    let copy = LibraryCopy::open(dir.path(), b"library one")?;
    assert_eq!(copy.path(), path);
    assert_eq!(fs::read(&path)?, b"library one");
    Ok(())
}

#[test]
fn different_libraries_get_different_files() -> TestResult {
    let dir = tempfile::tempdir()?;
    let one = LibraryCopy::open(dir.path(), b"library one")?;
    let two = LibraryCopy::open(dir.path(), b"library two")?;
    assert_ne!(one.path(), two.path());
    assert_eq!(fs::read(two.path())?, b"library two");
    Ok(())
}

#[cfg(windows)]
#[test]
fn nobody_can_change_a_copy_while_it_is_loaded() -> TestResult {
    let dir = tempfile::tempdir()?;
    let copy = LibraryCopy::open(dir.path(), b"library one")?;
    assert!(fs::write(copy.path(), b"tampered").is_err());
    assert!(fs::remove_file(copy.path()).is_err());
    // Readers, such as the loader, still get in.
    assert_eq!(fs::read(copy.path())?, b"library one");
    let path = copy.path().to_owned();
    drop(copy);
    fs::write(&path, b"tampered")?;
    Ok(())
}
