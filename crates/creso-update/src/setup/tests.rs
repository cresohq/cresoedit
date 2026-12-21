use std::error::Error;
use std::fs;

use super::*;
use crate::UpdateError;
use crate::apply::stage_setup;

type TestResult = Result<(), Box<dyn Error>>;

const SETUP: &str = "cresoedit-2.3.0-windows-x86_64-setup.exe";

#[test]
fn a_verified_setup_gets_its_name_and_a_failed_one_leaves_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let staged = dir.path().join("updates ü");
    let setup = stage_setup(&staged, SETUP, |partial| {
        assert!(partial.to_string_lossy().ends_with(".part"));
        fs::write(partial, b"verified").map_err(UpdateError::from)
    })?;
    assert_eq!(setup, staged.join(SETUP));
    assert_eq!(fs::read(&setup)?, b"verified");

    // A failed check (here after writing part of the file) leaves neither name behind and keeps
    // no unverified program; an earlier verified one is untouched until a new one is verified.
    let result = stage_setup(&staged, SETUP, |partial| {
        fs::write(partial, b"tampered")?;
        Err(UpdateError::Signature(String::from("test")))
    });
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    assert!(!staged.join(format!("{SETUP}.part")).exists());
    assert_eq!(fs::read(&setup)?, b"verified");

    let again = stage_setup(&staged, SETUP, |partial| {
        fs::write(partial, b"newer").map_err(UpdateError::from)
    })?;
    assert_eq!(fs::read(again)?, b"newer");
    Ok(())
}

#[test]
fn the_setup_result_is_read_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(SETUP_RESULT_FILE);
    // The format `creso-setup` writes (see its `update` module).
    fs::write(
        &path,
        r#"{"version":"2.3.0","ok":false,"message":"CresoEdit is still running. The previous version was kept.","restarted":true}"#,
    )?;
    assert_eq!(
        take_setup_result(&path),
        Some(SetupResult {
            version: String::from("2.3.0"),
            ok: false,
            message: String::from("CresoEdit is still running. The previous version was kept."),
        })
    );
    assert!(!path.exists());
    assert_eq!(take_setup_result(&path), None);

    for damaged in ["", "{", "[]", r#"{"ok":true}"#] {
        fs::write(&path, damaged)?;
        assert_eq!(take_setup_result(&path), None, "{damaged}");
        assert!(!path.exists(), "a damaged result is reported at most once");
    }
    fs::write(&path, vec![b' '; 64 * 1024])?;
    assert_eq!(take_setup_result(&path), None);
    assert!(!path.exists());
    Ok(())
}

#[test]
fn cleaning_removes_only_staged_setup_programs() -> TestResult {
    let dir = tempfile::tempdir()?;
    for name in [
        SETUP,
        "cresoedit-2.2.0-windows-x86_64-setup.exe.part",
        "notes.txt",
        "cresoedit-2.3.0-linux-x86_64.tar.gz",
        "other-setup.exe",
    ] {
        fs::write(dir.path().join(name), b"x")?;
    }
    fs::create_dir(dir.path().join("cresoedit-folder-setup.exe"))?;
    clean_staged(dir.path());
    let mut left: Vec<String> = fs::read_dir(dir.path())?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()?;
    left.sort();
    assert_eq!(
        left,
        [
            "cresoedit-2.3.0-linux-x86_64.tar.gz",
            "cresoedit-folder-setup.exe",
            "notes.txt",
            "other-setup.exe"
        ]
    );
    clean_staged(&dir.path().join("missing"));
    Ok(())
}

#[test]
fn starting_a_missing_setup_program_fails() -> TestResult {
    let dir = tempfile::tempdir()?;
    let missing = dir.path().join(SETUP);
    assert!(start_setup(&missing, &dir.path().join(SETUP_RESULT_FILE)).is_err());
    Ok(())
}
