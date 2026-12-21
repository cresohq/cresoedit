use std::cell::{Cell, RefCell};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use super::{UpdateOutcome, finish_update, update, write_outcome};
use crate::install::Lock;
use crate::registry::FileRegistry;
use crate::test_support::{FakeShell, FlakyRegistry, setup_exe};
use crate::{InstallOptions, Locations, Payload, SetupError, install};

type TestResult = Result<(), Box<dyn Error>>;

fn options(root: &Path, version: &str) -> InstallOptions {
    InstallOptions {
        locations: Locations::sandbox(root),
        version: version.to_owned(),
        explorer: None,
        path: None,
        allow_downgrade: false,
    }
}

fn package(root: &Path, version: &str) -> Result<Payload, Box<dyn Error>> {
    let files = [("cresoedit.exe", version), ("bin/cresoedit.exe", version)];
    Ok(Payload::open(&setup_exe(
        root,
        &format!("setup-{version}.exe"),
        &files,
    )?)?)
}

fn registry(root: &Path) -> Result<FileRegistry, SetupError> {
    FileRegistry::open(&root.join("registry.json"))
}

/// Installs `version` the normal way, as the user did before updating.
fn installed(root: &Path, version: &str) -> TestResult {
    install(
        &mut package(root, version)?,
        &options(root, version),
        &mut registry(root)?,
        &FakeShell::default(),
    )?;
    Ok(())
}

fn install_dir(root: &Path) -> PathBuf {
    Locations::sandbox(root).install_dir
}

fn app(root: &Path) -> PathBuf {
    install_dir(root).join("cresoedit.exe")
}

/// Runs [`finish_update`] with restart on and returns the final outcome and every report.
fn finish(
    outcome: UpdateOutcome,
    root: &Path,
    shell: &FakeShell,
) -> (UpdateOutcome, Vec<(UpdateOutcome, usize)>) {
    let reports = RefCell::new(Vec::new());
    let done = finish_update(outcome, &install_dir(root), shell, true, &mut |outcome| {
        // What was reported, and how many programs had been started by then.
        reports
            .borrow_mut()
            .push((outcome.clone(), shell.started.borrow().len()));
    });
    (done, reports.into_inner())
}

#[test]
fn an_update_waits_for_the_app_then_reports_before_it_restarts() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    installed(root, "3.6.0")?;
    let shell = FakeShell::default();
    shell.busy.borrow_mut().push(app(root));
    let waits = Cell::new(0);
    // The app exits after the second wait.
    let mut wait = || {
        waits.set(waits.get() + 1);
        if waits.get() == 2 {
            shell.busy.borrow_mut().clear();
        }
        true
    };
    let outcome = update(
        &mut package(root, "3.7.0")?,
        &options(root, "3.7.0"),
        &mut registry(root)?,
        &shell,
        &mut wait,
    );
    assert_eq!(waits.get(), 2);
    assert!(
        outcome.ok && shell.started.borrow().is_empty(),
        "{outcome:?}"
    );
    let (done, reports) = finish(outcome, root, &shell);
    let expected = UpdateOutcome {
        version: String::from("3.7.0"),
        ok: true,
        message: String::new(),
        restarted: true,
    };
    assert_eq!(done, expected);
    // Written once, before the new version started (it reads the report when it starts).
    assert_eq!(reports, [(expected, 0)]);
    assert_eq!(fs::read_to_string(app(root))?, "3.7.0");
    assert_eq!(*shell.started.borrow(), [app(root)]);
    Ok(())
}

#[test]
fn an_app_that_keeps_running_leaves_the_old_version_and_restarts_it() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    installed(root, "3.6.0")?;
    let shell = FakeShell::default();
    shell.busy.borrow_mut().push(app(root));
    let waits = Cell::new(0);
    let outcome = update(
        &mut package(root, "3.7.0")?,
        &options(root, "3.7.0"),
        &mut registry(root)?,
        &shell,
        &mut || {
            waits.set(waits.get() + 1);
            waits.get() < 3
        },
    );
    assert!(!outcome.ok);
    assert!(
        outcome.message.contains("MCP server") && outcome.message.contains("was kept"),
        "{}",
        outcome.message
    );
    assert_eq!(waits.get(), 3);
    let (done, _) = finish(outcome, root, &shell);
    assert!(done.restarted);
    assert_eq!(fs::read_to_string(app(root))?, "3.6.0");
    Ok(())
}

#[test]
fn a_failed_step_restores_and_restarts_the_previous_version() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    installed(root, "3.6.0")?;
    let shell = FakeShell::default();
    // The first registry write of the upgrade fails after the new files are in place.
    let mut flaky = FlakyRegistry {
        inner: registry(root)?,
        sets: 0,
        fail_at: Some(1),
    };
    let outcome = update(
        &mut package(root, "3.7.0")?,
        &options(root, "3.7.0"),
        &mut flaky,
        &shell,
        &mut || true,
    );
    assert!(!outcome.ok);
    assert!(
        outcome.message.contains("previous version was restored"),
        "{}",
        outcome.message
    );
    let (done, _) = finish(outcome, root, &shell);
    assert!(done.restarted);
    assert_eq!(fs::read_to_string(app(root))?, "3.6.0");
    assert_eq!(*shell.started.borrow(), [app(root)]);
    Ok(())
}

#[test]
fn an_update_never_installs_fresh_or_downgrades() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let outcome = update(
        &mut package(root, "3.7.0")?,
        &options(root, "3.7.0"),
        &mut registry(root)?,
        &shell,
        &mut || true,
    );
    assert!(!outcome.ok);
    let (done, reports) = finish(outcome, root, &shell);
    assert!(!done.restarted, "nothing to start");
    assert_eq!(reports.len(), 1);
    assert!(!install_dir(root).exists());

    installed(root, "3.7.0")?;
    let mut downgrade = options(root, "3.6.0");
    downgrade.allow_downgrade = true;
    let outcome = update(
        &mut package(root, "3.6.0")?,
        &downgrade,
        &mut registry(root)?,
        &shell,
        &mut || true,
    );
    assert!(
        !outcome.ok,
        "an older signed setup cannot roll the install back"
    );
    assert_eq!(fs::read_to_string(app(root))?, "3.7.0");
    Ok(())
}

#[test]
fn a_restart_that_fails_is_reported_again() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    installed(root, "3.6.0")?;
    let shell = FakeShell::default();
    shell.fail_start.set(true);
    let outcome = update(
        &mut package(root, "3.7.0")?,
        &options(root, "3.7.0"),
        &mut registry(root)?,
        &shell,
        &mut || true,
    );
    let (done, reports) = finish(outcome, root, &shell);
    assert!(done.ok && !done.restarted);
    let flags: Vec<bool> = reports
        .iter()
        .map(|(outcome, _)| outcome.restarted)
        .collect();
    assert_eq!(flags, [true, false]);
    let file = root.join("state ü/update-result.json");
    write_outcome(&file, &done)?;
    assert_eq!(
        fs::read_to_string(&file)?,
        r#"{"version":"3.7.0","ok":true,"message":"","restarted":false}"#
    );
    Ok(())
}

#[test]
fn a_held_lock_waits_but_a_lock_file_left_by_a_killed_setup_does_not() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    installed(root, "3.6.0")?;
    let locations = Locations::sandbox(root);
    let lock_file = locations.parent().join("CresoEdit.setup.lock");
    let shell = FakeShell::default();

    // Another setup runs: its lock is held, so the update waits and finally gives up.
    let held = Lock::take(&locations)?;
    let outcome = update(
        &mut package(root, "3.7.0")?,
        &options(root, "3.7.0"),
        &mut registry(root)?,
        &shell,
        &mut || false,
    );
    assert!(!outcome.ok && outcome.message.contains("Another CresoEdit setup"));
    drop(held);
    assert!(!lock_file.exists());

    // A setup that was killed leaves the file but no lock: the next one proceeds.
    fs::write(&lock_file, b"")?;
    let outcome = update(
        &mut package(root, "3.7.0")?,
        &options(root, "3.7.0"),
        &mut registry(root)?,
        &shell,
        &mut || false,
    );
    assert!(outcome.ok, "{outcome:?}");
    assert!(!lock_file.exists());
    Ok(())
}
