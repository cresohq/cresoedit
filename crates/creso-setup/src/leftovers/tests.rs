use std::cell::Cell;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{is_setup_folder, remove_recorded, remove_replaced, retry_in_use};
use crate::files::IN_USE_ATTEMPTS;
use crate::test_support::{FakeShell, setup_exe};
use crate::{
    FileRegistry, InstallOptions, Installed, Locations, MANIFEST_NAME, Manifest, Payload,
    SetupError, install,
};

type TestResult = Result<(), Box<dyn Error>>;

/// A folder next to the install folder with these files.
fn sibling(locations: &Locations, name: &str, files: &[&str]) -> io::Result<PathBuf> {
    let dir = locations.parent().join(name);
    fs::create_dir_all(&dir)?;
    for file in files {
        let path = dir.join(file);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, "x")?;
    }
    Ok(dir)
}

fn record(dir: &Path, files: &[&str]) -> Result<Manifest, SetupError> {
    let manifest = Manifest {
        version: "3.5.0".into(),
        files: files.iter().map(|name| (*name).to_owned()).collect(),
        ..Manifest::default()
    };
    manifest.write(dir)?;
    Ok(manifest)
}

fn run(root: &Path, version: &str, shell: &FakeShell) -> Result<Installed, Box<dyn Error>> {
    let files = [("cresoedit.exe", version), ("bin/cresoedit.exe", version)];
    let exe = setup_exe(root, &format!("setup-{version}.exe"), &files)?;
    let options = InstallOptions {
        locations: Locations::sandbox(root),
        version: version.to_owned(),
        explorer: None,
        path: None,
        allow_downgrade: false,
    };
    let mut registry = FileRegistry::open(&root.join("registry.json"))?;
    Ok(install(
        &mut Payload::open(&exe)?,
        &options,
        &mut registry,
        shell,
    )?)
}

#[test]
fn only_names_setup_gives_its_folders_match() {
    assert!(is_setup_folder(
        "CresoEdit.setup-new-2896-1797960328521879100",
        "new"
    ));
    for other in [
        "CresoEdit",
        "CresoEdit.setup.lock",
        "CresoEdit.setup-new-",
        "CresoEdit.setup-new-1",
        "CresoEdit.setup-new-1-",
        "CresoEdit.setup-new-1-2-3",
        "CresoEdit.setup-new-mine-2",
        "CresoEdit.setup-old-1-2",
        "Other.setup-new-1-2",
    ] {
        assert!(!is_setup_folder(other, "new"), "{other}");
    }
}

#[test]
fn deleting_is_retried_only_while_a_file_is_in_use() {
    let left = |kind: io::ErrorKind| vec![(PathBuf::from("bin/cresoedit.exe"), kind.into())];
    let tries = Cell::new(0);
    let count = || tries.set(tries.get() + 1);

    let result = retry_in_use(
        || {
            count();
            if tries.get() < 4 {
                left(io::ErrorKind::PermissionDenied)
            } else {
                Vec::new()
            }
        },
        || {},
    );
    assert!(result.is_empty());
    assert_eq!(tries.replace(0), 4);

    let result = retry_in_use(
        || {
            count();
            left(io::ErrorKind::PermissionDenied)
        },
        || {},
    );
    assert_eq!(result.len(), 1);
    assert_eq!(tries.replace(0), IN_USE_ATTEMPTS + 1);

    let result = retry_in_use(
        || {
            count();
            left(io::ErrorKind::Other)
        },
        || {},
    );
    assert_eq!((result.len(), tries.get()), (1, 1));
}

/// A virus scanner that holds the fresh program for a moment.
#[cfg(windows)]
#[test]
fn a_staging_folder_goes_once_its_program_is_released() -> TestResult {
    use std::os::windows::fs::OpenOptionsExt as _;
    let temp = tempfile::tempdir()?;
    let locations = Locations::sandbox(temp.path());
    let dir = sibling(
        &locations,
        "CresoEdit.setup-new-1-2",
        &["bin/cresoedit.exe"],
    )?;
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dir.join("bin/cresoedit.exe"))?;
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        drop(held);
    });
    super::discard_staging(&dir);
    assert!(!dir.exists());
    assert!(release.join().is_ok());
    Ok(())
}

#[test]
fn every_run_removes_old_staging_folders_and_nothing_else() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let locations = Locations::sandbox(root);
    let shell = FakeShell::default();
    let files = ["cresoedit.exe", "bin/cresoedit.exe", "addons/a.zip"];
    let stale = sibling(&locations, "CresoEdit.setup-new-2896-17979603", &files)?;
    let running = sibling(&locations, "CresoEdit.setup-new-1-1", &files)?;
    shell
        .busy
        .borrow_mut()
        .push(running.join("bin/cresoedit.exe"));
    let others = [
        sibling(&locations, "Other", &files)?,
        sibling(&locations, "CresoEdit.setup-new-notes", &files)?,
    ];

    run(root, "3.6.0", &shell)?;
    assert!(!stale.exists());
    assert!(
        running.join("cresoedit.exe").is_file(),
        "a folder with a program in use stays complete"
    );
    for other in &others {
        assert!(other.join("addons/a.zip").is_file(), "{}", other.display());
    }

    // A refused run cleans up too, and the update loop calls it once per attempt.
    shell.busy.borrow_mut().clear();
    let error = run(root, "3.5.0", &shell).err().ok_or("a downgrade ran")?;
    assert!(error.to_string().contains("--allow-downgrade"), "{error}");
    assert!(!running.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_linked_staging_folder_is_not_followed() -> TestResult {
    let temp = tempfile::tempdir()?;
    let locations = Locations::sandbox(temp.path());
    let target = sibling(&locations, "Elsewhere", &["mine.txt"])?;
    std::os::unix::fs::symlink(&target, locations.parent().join("CresoEdit.setup-new-1-2"))?;
    super::remove_staging(&locations, &FakeShell::default());
    assert!(target.join("mine.txt").is_file());
    Ok(())
}

#[test]
fn a_replaced_version_goes_after_a_successful_install_and_user_files_move() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let locations = Locations::sandbox(root);
    let shell = FakeShell::default();
    let names = ["cresoedit.exe", "bin/cresoedit.exe", MANIFEST_NAME];
    let old = sibling(&locations, "CresoEdit.setup-old-1-2", &names)?;
    record(&old, &names)?;
    let failed = sibling(&locations, "CresoEdit.setup-failed-1-3", &names)?;
    record(&failed, &names)?;
    let mixed = sibling(&locations, "CresoEdit.setup-old-1-4", &names)?;
    record(&mixed, &names)?;
    fs::write(mixed.join("notes.txt"), "mine")?;
    let unknown = sibling(&locations, "CresoEdit.setup-old-1-5", &["cresoedit.exe"])?;
    let running = sibling(&locations, "CresoEdit.setup-old-1-6", &names)?;
    record(&running, &names)?;
    shell
        .busy
        .borrow_mut()
        .push(running.join("bin/cresoedit.exe"));

    // The backup may be the only working version until an install has succeeded.
    shell.fail_shortcut.set(true);
    assert!(run(root, "3.6.0", &shell).is_err());
    assert!(old.join("cresoedit.exe").is_file() && failed.join("cresoedit.exe").is_file());

    shell.fail_shortcut.set(false);
    let done = run(root, "3.6.0", &shell)?;
    assert!(!old.exists() && !failed.exists() && !mixed.exists());
    assert_eq!(done.kept, ["notes.txt"]);
    assert_eq!(done.left_behind, Vec::<PathBuf>::new());
    let moved = locations.install_dir.join("notes.txt");
    assert_eq!(
        fs::read_to_string(moved)?,
        "mine",
        "files the user added move into the install"
    );
    assert!(
        unknown.join("cresoedit.exe").is_file(),
        "without a record nothing is known to belong to setup"
    );
    assert!(running.join("cresoedit.exe").is_file() && running.join(MANIFEST_NAME).is_file());
    Ok(())
}

#[test]
fn the_backup_of_this_run_is_left_to_it() -> TestResult {
    let temp = tempfile::tempdir()?;
    let locations = Locations::sandbox(temp.path());
    let names = ["cresoedit.exe", MANIFEST_NAME];
    let current = sibling(&locations, "CresoEdit.setup-old-1-2", &names)?;
    record(&current, &names)?;
    let cleaned = |current: Option<&Path>| {
        let mut seen = Vec::new();
        remove_replaced(&locations, &FakeShell::default(), current, |dir, record| {
            seen.push((dir.to_path_buf(), record.version.clone()));
        });
        seen
    };
    assert_eq!(cleaned(Some(&current)), []);
    assert_eq!(cleaned(None), [(current, "3.5.0".to_owned())]);
    Ok(())
}

#[test]
fn the_record_stays_until_everything_it_names_is_gone() -> TestResult {
    let temp = tempfile::tempdir()?;
    let locations = Locations::sandbox(temp.path());
    // A folder in place of a recorded file cannot be deleted as a file.
    let dir = sibling(&locations, "app", &["a.txt", "tool.exe/x"])?;
    let manifest = record(&dir, &["a.txt", "tool.exe", MANIFEST_NAME])?;
    assert_eq!(
        remove_recorded(&dir, &manifest.files),
        [dir.join("tool.exe")]
    );
    assert_eq!(Manifest::read(&dir)?, Some(manifest.clone()));
    fs::remove_file(dir.join("tool.exe/x"))?;
    fs::remove_dir(dir.join("tool.exe"))?;
    assert_eq!(
        remove_recorded(&dir, &manifest.files),
        Vec::<PathBuf>::new()
    );
    assert!(!dir.exists());
    Ok(())
}
