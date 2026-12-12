use std::error::Error;
use std::fs::{self, File};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

const SCRIPT: &[u8] = b"#!/bin/sh\nprintf ok\n";

fn binary(directory: &Path, bytes: &[u8]) -> NativeBinary {
    NativeBinary::in_directory(Source::Bytes(Arc::from(bytes)), directory.to_owned())
}

/// Spawns the binary and returns its stdout.
fn run(binary: &NativeBinary) -> Result<String, Box<dyn Error>> {
    let mut command = binary.command()?;
    command.stdout(std::process::Stdio::piped());
    let output = binary.spawn(&mut command)?.wait_with_output()?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn generation(binary: &NativeBinary) -> u64 {
    binary.state().generation
}

fn mode(path: &Path) -> std::io::Result<u32> {
    use std::os::unix::fs::PermissionsExt as _;
    Ok(fs::metadata(path)?.permissions().mode() & 0o777)
}

#[test]
fn extracts_lazily_into_a_private_directory() -> TestResult {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("cresoedit").join(DIRECTORY);
    let binary = binary(&directory, SCRIPT);
    // Creating the binary writes nothing.
    assert!(!directory.exists());
    let path = binary.path()?;
    assert_eq!(path.parent(), Some(directory.as_path()));
    assert_eq!(fs::read(&path)?, SCRIPT);
    assert_eq!(mode(&directory)?, 0o700);
    assert_eq!(mode(&path)?, 0o700);
    assert_eq!(binary.path()?, path);
    assert_eq!(run(&binary)?, "ok");
    drop(binary);
    assert!(
        !path.exists(),
        "the extracted file is deleted with its binary"
    );
    Ok(())
}

#[test]
fn an_existing_directory_is_made_private() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir()?;
    let directory = root.path().join(DIRECTORY);
    fs::create_dir(&directory)?;
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o755))?;
    prepare_directory(&directory)?;
    assert_eq!(mode(&directory)?, 0o700);
    Ok(())
}

#[test]
fn a_deleted_executable_is_extracted_again_once() -> TestResult {
    let root = tempfile::tempdir()?;
    let binary = binary(root.path(), SCRIPT);
    let path = binary.path()?;
    // A temp cleaner removes the whole directory while the app runs.
    fs::remove_dir_all(root.path())?;
    assert_eq!(run(&binary)?, "ok");
    assert_eq!(binary.path()?, path, "the executable keeps its path");
    assert_eq!(generation(&binary), 1);
    assert_eq!(run(&binary)?, "ok");
    assert_eq!(generation(&binary), 1);
    Ok(())
}

#[test]
fn an_executable_without_permission_is_extracted_again() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir()?;
    let binary = binary(root.path(), SCRIPT);
    let path = binary.path()?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    assert_eq!(run(&binary)?, "ok");
    assert_eq!(mode(&path)?, 0o700);
    assert_eq!(generation(&binary), 1);
    Ok(())
}

#[test]
fn a_repair_from_another_thread_is_not_repeated() -> TestResult {
    let root = tempfile::tempdir()?;
    let binary = binary(root.path(), SCRIPT);
    let path = binary.path()?;
    let seen = generation(&binary);
    binary.repair(seen)?;
    let repaired = fs::metadata(&path)?.modified()?;
    // A second thread that failed before the first repair finds it already done.
    binary.repair(seen)?;
    assert_eq!(fs::metadata(&path)?.modified()?, repaired);
    assert_eq!(generation(&binary), seen + 1);
    Ok(())
}

#[test]
fn only_a_missing_or_non_executable_file_is_repaired() -> TestResult {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir()?;
    let intact = root.path().join("intact");
    fs::write(&intact, SCRIPT)?;
    fs::set_permissions(&intact, fs::Permissions::from_mode(0o700))?;
    let missing = Error::from(ErrorKind::NotFound);
    let denied = Error::from(ErrorKind::PermissionDenied);
    assert!(needs_repair(&missing, &root.path().join("gone")));
    // An intact file that cannot run (a `noexec` mount, a missing interpreter) stays as it is.
    assert!(!needs_repair(&denied, &intact));
    assert!(!needs_repair(&missing, &intact));
    assert!(!needs_repair(
        &Error::from(ErrorKind::ExecutableFileBusy),
        Path::new("/gone")
    ));
    fs::set_permissions(&intact, fs::Permissions::from_mode(0o600))?;
    assert!(needs_repair(&denied, &intact));
    Ok(())
}

#[test]
fn an_intact_executable_that_cannot_run_is_not_extracted_again() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir()?;
    // The interpreter is not executable, so `exec` fails with `EACCES` although the extracted
    // file is fine, as on a cache directory mounted `noexec`.
    let interpreter = root.path().join("interpreter");
    fs::write(&interpreter, b"")?;
    fs::set_permissions(&interpreter, fs::Permissions::from_mode(0o600))?;
    let script = format!("#!{}\n", interpreter.display());
    let binary = binary(&root.path().join(DIRECTORY), script.as_bytes());
    for _ in 0..2 {
        let error = binary
            .command()
            .and_then(|mut command| binary.spawn(&mut command))
            .err()
            .ok_or("the script must not start")?;
        assert!(
            error
                .to_string()
                .contains("Could not start the extension at")
        );
    }
    assert_eq!(generation(&binary), 0);
    Ok(())
}

#[test]
fn a_repair_that_fails_again_reports_the_path() -> TestResult {
    let root = tempfile::tempdir()?;
    let binary = binary(root.path(), SCRIPT);
    let path = binary.path()?;
    // The executable keeps failing: here the command names a file that never exists.
    let mut command = Command::new(root.path().join("missing"));
    let error = binary
        .spawn(&mut command)
        .err()
        .ok_or("spawning a missing file must fail")?;
    assert!(error.to_string().contains("Could not start the extension"));
    assert_eq!(generation(&binary), 1);
    assert!(path.is_file());
    Ok(())
}

#[test]
fn the_sweep_keeps_locked_files_and_deletes_leftovers() -> TestResult {
    let root = tempfile::tempdir()?;
    let directory = root.path();
    let live = binary(directory, SCRIPT);
    let live_path = live.path()?;
    let leftover = directory.join("ext-crashed");
    fs::write(&leftover, SCRIPT)?;
    let an_hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for old in [&live_path, &leftover] {
        File::options()
            .write(true)
            .open(old)?
            .set_modified(an_hour_ago)?;
    }
    // Another instance may have just created this one and not locked it yet.
    let fresh = directory.join("ext-fresh");
    fs::write(&fresh, SCRIPT)?;
    let stray_directory = directory.join("stray");
    fs::create_dir(&stray_directory)?;
    sweep(directory);
    assert!(live_path.is_file(), "a locked executable stays");
    assert!(!leftover.exists());
    assert!(fresh.is_file(), "a brand-new file stays");
    assert!(!stray_directory.exists());
    // The lock does not block anyone from running the executable.
    assert_eq!(run(&live)?, "ok");
    Ok(())
}

#[test]
fn archives_are_read_on_extraction() -> TestResult {
    let root = tempfile::tempdir()?;
    let binary = NativeBinary::in_directory(
        Source::Archive {
            path: root.path().join("missing.zip"),
            manifest: Box::new(crate::addons::AddonStore::bundled_color_picker()?),
        },
        root.path().join(DIRECTORY),
    );
    assert!(matches!(binary.path(), Err(ExtensionError::Io(_))));
    Ok(())
}
