use std::error::Error;
use std::fs;
use std::path::Path;

use crate::install::{InstallOptions, install};
use crate::registry::FileRegistry;
use crate::test_support::{FakeShell, setup_exe};
use crate::{Locations, Payload, SetupError, uninstall};

type TestResult = Result<(), Box<dyn Error>>;

fn installed(root: &Path, shell: &FakeShell, version: &str) -> Result<Locations, Box<dyn Error>> {
    let exe = setup_exe(
        root,
        &format!("setup-{version}.exe"),
        &[("cresoedit.exe", version), ("bin/cresoedit.exe", version)],
    )?;
    let options = InstallOptions {
        locations: Locations::sandbox(root),
        version: version.to_owned(),
        explorer: None,
        path: None,
        allow_downgrade: false,
    };
    let mut registry = FileRegistry::open(&root.join("registry.json"))?;
    install(&mut Payload::open(&exe)?, &options, &mut registry, shell)?;
    Ok(options.locations)
}

fn registry(root: &Path) -> Result<FileRegistry, SetupError> {
    FileRegistry::open(&root.join("registry.json"))
}

#[test]
fn empty_folders_and_another_programs_shortcut_stay() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let locations = installed(root, &shell, "3.6.0")?;
    let dir = &locations.install_dir;
    fs::create_dir_all(dir.join("scratch/empty"))?;

    // An upgrade carries the empty folder over.
    installed(root, &shell, "3.6.1")?;
    assert!(dir.join("scratch/empty").is_dir());
    assert_eq!(
        fs::read_dir(locations.parent())?.count(),
        1,
        "no backup left"
    );

    // The user points the shortcut at a portable copy; uninstall leaves it.
    fs::write(locations.shortcut(), r"D:\Portable\CresoEdit\cresoedit.exe")?;
    let done = uninstall(&locations, &mut registry(root)?, &shell, None)?;
    assert!(locations.shortcut().is_file());
    assert!(dir.join("scratch/empty").is_dir());
    assert_eq!(done.failed, Vec::<std::path::PathBuf>::new());
    Ok(())
}

#[test]
fn only_a_listed_running_program_is_deleted_after_exit() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let locations = installed(root, &shell, "3.6.0")?;
    let copy = locations.install_dir.join("my-setup-copy.exe");
    fs::write(&copy, "the user's")?;
    let done = uninstall(&locations, &mut registry(root)?, &shell, Some(&copy))?;
    assert_eq!(done.delete_after_exit, None);
    assert_eq!(done.kept, std::slice::from_ref(&copy));
    assert_eq!(fs::read_to_string(&copy)?, "the user's");
    Ok(())
}

#[test]
fn a_rollback_with_a_new_file_held_open_says_where_everything_is() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let locations = installed(root, &shell, "3.6.0")?;
    let dir = &locations.install_dir;
    fs::write(dir.join("notes.txt"), "mine")?;
    fs::write(locations.shortcut(), "a shortcut from before")?;
    let registry_before = fs::read_to_string(root.join("registry.json"))?;

    shell.fail_shortcut.set(true);
    shell.hold.set(true);
    let result = installed(root, &shell, "3.6.1");
    let error = result
        .err()
        .and_then(|err| err.downcast::<SetupError>().ok())
        .ok_or("expected a setup error")?;
    drop(shell.held.borrow_mut().take());
    // The registry and the shortcut always come back.
    assert_eq!(
        fs::read_to_string(root.join("registry.json"))?,
        registry_before
    );
    assert_eq!(
        fs::read_to_string(locations.shortcut())?,
        "a shortcut from before"
    );
    if cfg!(windows) {
        // Windows cannot rename a folder with an open file: the new version stays complete
        // (with the user's file), and the error names the folder with the previous one.
        let SetupError::RollbackIncomplete { detail, .. } = &*error else {
            return Err(format!("{error:?}").into());
        };
        assert!(detail.contains("CresoEdit.setup-old-"), "{detail}");
        assert_eq!(fs::read_to_string(dir.join("cresoedit.exe"))?, "3.6.1");
        assert_eq!(fs::read_to_string(dir.join("notes.txt"))?, "mine");
        // Setup still knows the folder and runs again once the file is closed.
        shell.fail_shortcut.set(false);
        installed(root, &shell, "3.6.1")?;
    } else {
        assert!(matches!(*error, SetupError::RolledBack(_)), "{error:?}");
        assert_eq!(fs::read_to_string(dir.join("cresoedit.exe"))?, "3.6.0");
        assert_eq!(fs::read_to_string(dir.join("notes.txt"))?, "mine");
    }
    Ok(())
}

#[test]
fn a_rollback_puts_back_the_shortcut_it_found() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let locations = installed(root, &shell, "3.6.0")?;
    fs::write(locations.shortcut(), "a shortcut from before")?;
    shell.fail_shortcut.set(true);
    assert!(installed(root, &shell, "3.6.1").is_err());
    assert_eq!(
        fs::read_to_string(locations.shortcut())?,
        "a shortcut from before"
    );
    assert_eq!(
        fs::read_to_string(locations.install_dir.join("cresoedit.exe"))?,
        "3.6.0"
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn a_junction_as_install_folder_is_refused() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let elsewhere = root.join("elsewhere");
    fs::create_dir_all(&elsewhere)?;
    let locations = installed(&elsewhere, &shell, "3.6.0")?;
    let sandbox = Locations::sandbox(&root.join("sandbox"));
    fs::create_dir_all(sandbox.parent())?;
    let status = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&sandbox.install_dir)
        .arg(&locations.install_dir)
        .status()?;
    assert!(status.success());
    let result = uninstall(&sandbox, &mut registry(root)?, &shell, None);
    assert!(matches!(result, Err(SetupError::Linked(_))), "{result:?}");
    assert!(locations.install_dir.join("cresoedit.exe").is_file());
    fs::remove_dir(&sandbox.install_dir)?;
    Ok(())
}
