use std::error::Error;
use std::fs;
use std::path::Path;

use super::{InstallOptions, install};
use crate::registry::{FileRegistry, Registry, Value};
use crate::test_support::{FakeShell, FlakyRegistry, STUB, setup_exe};
use crate::{Integrations, Locations, Manifest, Payload, SetupError, UNINSTALL_KEY, uninstall};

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

fn package(root: &Path, version: &str, extra: &[(&str, &str)]) -> Result<Payload, Box<dyn Error>> {
    let mut files = vec![
        ("cresoedit.exe", version),
        ("bin/cresoedit.exe", version),
        ("LICENSE.txt", "GPL"),
    ];
    files.extend_from_slice(extra);
    let exe = setup_exe(root, &format!("setup-{version}.exe"), &files)?;
    Ok(Payload::open(&exe)?)
}

fn registry(root: &Path) -> Result<FileRegistry, SetupError> {
    FileRegistry::open(&root.join("registry.json"))
}

fn read(path: &Path) -> Result<String, std::io::Error> {
    fs::read_to_string(path)
}

#[test]
fn a_new_install_has_no_opt_ins_and_records_every_file() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let done = install(
        &mut package(root, "3.6.0", &[])?,
        &options(root, "3.6.0"),
        &mut registry(root)?,
        &shell,
    )?;
    assert_eq!(done.integrations, Integrations::default());
    let dir = Locations::sandbox(root).install_dir;
    assert_eq!(read(&dir.join("cresoedit.exe"))?, "3.6.0");
    assert_eq!(fs::read(dir.join("uninstall.exe"))?, STUB);
    let manifest = Manifest::read(&dir)?.ok_or("no record")?;
    assert_eq!(
        manifest.files,
        [
            "LICENSE.txt",
            "bin/cresoedit.exe",
            "cresoedit.exe",
            "install.json",
            "uninstall.exe"
        ]
    );
    let registry = registry(root)?;
    assert_eq!(registry.get("Environment", "Path")?, None);
    assert_eq!(
        registry.get(r"Software\Classes\*\shell\CresoEdit\command", "")?,
        None
    );
    assert!(registry.get(UNINSTALL_KEY, "DisplayName")?.is_some());
    assert!(Locations::sandbox(root).shortcut().is_file());
    assert_eq!(
        fs::read_dir(root.join(r"LocalAppData\Programs"))?.count(),
        1,
        "no staging or lock left"
    );
    Ok(())
}

#[test]
fn an_upgrade_keeps_user_files_and_earlier_choices_and_drops_old_files() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let mut first = options(root, "3.5.0");
    first.explorer = Some(true);
    first.path = Some(true);
    install(
        &mut package(root, "3.5.0", &[("old-only.dll", "x")])?,
        &first,
        &mut registry(root)?,
        &shell,
    )?;
    let dir = Locations::sandbox(root).install_dir;
    fs::create_dir_all(dir.join("addons"))?;
    fs::write(dir.join("addons/mine.zip"), "user add-on")?;
    let appdata = root.join(r"AppData\cresoedit\config.toml");
    fs::create_dir_all(appdata.parent().ok_or("no parent")?)?;
    fs::write(&appdata, "theme = 'dark'")?;

    let done = install(
        &mut package(root, "3.6.0", &[])?,
        &options(root, "3.6.0"),
        &mut registry(root)?,
        &shell,
    )?;
    assert_eq!(done.previous.as_deref(), Some("3.5.0"));
    assert_eq!(
        done.integrations,
        Integrations {
            explorer: true,
            path: true
        }
    );
    assert_eq!(done.kept, ["addons/mine.zip"]);
    assert_eq!(done.left_behind, Vec::<std::path::PathBuf>::new());
    assert_eq!(read(&dir.join("cresoedit.exe"))?, "3.6.0");
    assert_eq!(read(&dir.join("addons/mine.zip"))?, "user add-on");
    assert!(!dir.join("old-only.dll").exists());
    assert_eq!(read(&appdata)?, "theme = 'dark'");
    let path = registry(root)?
        .get("Environment", "Path")?
        .ok_or("no PATH")?;
    assert_eq!(
        path.text().map(|text| text.matches("CresoEdit").count()),
        Some(1)
    );
    assert_eq!(
        fs::read_dir(root.join(r"LocalAppData\Programs"))?.count(),
        1,
        "no backup left"
    );
    Ok(())
}

#[test]
fn foreign_folders_downgrades_and_running_apps_stop_setup_before_any_change() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let dir = Locations::sandbox(root).install_dir;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("someone-else.txt"), "x")?;
    let result = install(
        &mut package(root, "3.6.0", &[])?,
        &options(root, "3.6.0"),
        &mut registry(root)?,
        &shell,
    );
    assert!(matches!(result, Err(SetupError::Foreign(_))), "{result:?}");
    fs::remove_file(dir.join("someone-else.txt"))?;

    install(
        &mut package(root, "3.6.0", &[])?,
        &options(root, "3.6.0"),
        &mut registry(root)?,
        &shell,
    )?;
    let result = install(
        &mut package(root, "3.5.0", &[])?,
        &options(root, "3.5.0"),
        &mut registry(root)?,
        &shell,
    );
    assert!(
        matches!(result, Err(SetupError::Downgrade { .. })),
        "{result:?}"
    );

    shell.busy.borrow_mut().push(dir.join("cresoedit.exe"));
    let result = install(
        &mut package(root, "3.7.0", &[])?,
        &options(root, "3.7.0"),
        &mut registry(root)?,
        &shell,
    );
    assert!(matches!(result, Err(SetupError::InUse(_))), "{result:?}");
    assert_eq!(read(&dir.join("cresoedit.exe"))?, "3.6.0");

    let mut downgrade = options(root, "3.5.0");
    downgrade.allow_downgrade = true;
    shell.busy.borrow_mut().clear();
    install(
        &mut package(root, "3.5.0", &[])?,
        &downgrade,
        &mut registry(root)?,
        &shell,
    )?;
    assert_eq!(read(&dir.join("cresoedit.exe"))?, "3.5.0");
    Ok(())
}

#[test]
fn a_failure_after_the_swap_restores_files_registry_and_user_files() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let mut first = options(root, "3.5.0");
    first.explorer = Some(true);
    install(
        &mut package(root, "3.5.0", &[])?,
        &first,
        &mut registry(root)?,
        &shell,
    )?;
    let dir = Locations::sandbox(root).install_dir;
    fs::write(dir.join("notes.txt"), "mine")?;
    let registry_before = read(&root.join("registry.json"))?;

    for fail_at in [1, 2] {
        let mut flaky = FlakyRegistry {
            inner: registry(root)?,
            sets: 0,
            fail_at: Some(fail_at),
        };
        let mut upgrade = options(root, "3.6.0");
        upgrade.path = Some(true);
        let result = install(
            &mut package(root, "3.6.0", &[])?,
            &upgrade,
            &mut flaky,
            &shell,
        );
        assert!(
            matches!(result, Err(SetupError::RolledBack(_))),
            "{fail_at}: {result:?}"
        );
        assert_eq!(read(&dir.join("cresoedit.exe"))?, "3.5.0");
        assert_eq!(read(&dir.join("notes.txt"))?, "mine");
        assert_eq!(
            read(&root.join("registry.json"))?,
            registry_before,
            "{fail_at}"
        );
    }
    shell.fail_shortcut.set(true);
    let result = install(
        &mut package(root, "3.6.0", &[])?,
        &options(root, "3.6.0"),
        &mut registry(root)?,
        &shell,
    );
    assert!(
        matches!(result, Err(SetupError::RolledBack(_))),
        "{result:?}"
    );
    assert_eq!(read(&dir.join("cresoedit.exe"))?, "3.5.0");
    assert_eq!(read(&root.join("registry.json"))?, registry_before);
    assert_eq!(
        fs::read_dir(root.join(r"LocalAppData\Programs"))?.count(),
        1
    );
    Ok(())
}

#[test]
fn uninstall_removes_only_what_setup_installed() -> TestResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shell = FakeShell::default();
    let mut first = options(root, "3.6.0");
    first.explorer = Some(true);
    first.path = Some(true);
    let mut registry = registry(root)?;
    registry.set("Environment", "Path", &Value::ExpandSz(r"C:\Tools".into()))?;
    install(
        &mut package(root, "3.6.0", &[])?,
        &first,
        &mut registry,
        &shell,
    )?;
    let locations = Locations::sandbox(root);
    let dir = &locations.install_dir;
    fs::write(dir.join("notes.txt"), "mine")?;

    shell.busy.borrow_mut().push(dir.join("bin/cresoedit.exe"));
    let busy = uninstall(&locations, &mut registry, &shell, None);
    assert!(matches!(busy, Err(SetupError::InUse(_))), "{busy:?}");
    assert!(dir.join("install.json").is_file());
    shell.busy.borrow_mut().clear();

    let running = dir.join("uninstall.exe");
    let done = uninstall(&locations, &mut registry, &shell, Some(&running))?;
    assert_eq!(done.kept, [dir.join("notes.txt")]);
    assert_eq!(done.delete_after_exit.as_deref(), Some(running.as_path()));
    assert!(
        running.is_file()
            && !dir.join("cresoedit.exe").exists()
            && !dir.join("install.json").exists()
    );
    assert_eq!(
        registry.get("Environment", "Path")?,
        Some(Value::ExpandSz(r"C:\Tools".into()))
    );
    assert_eq!(registry.get(UNINSTALL_KEY, "DisplayName")?, None);
    assert!(!locations.shortcut().exists());
    let again = uninstall(&locations, &mut registry, &shell, None);
    assert!(
        matches!(again, Err(SetupError::NotInstalled(_))),
        "{again:?}"
    );
    Ok(())
}
