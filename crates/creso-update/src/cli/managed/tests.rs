use std::cell::Cell;
use std::error::Error;
use std::fs::Permissions;
use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;
use crate::cli::tests::replacing::write_archive;
use crate::cli::{CliInstall, platform};
use crate::release::Asset;

type TestResult = Result<(), Box<dyn Error>>;

const VERSION: Version = Version::new(5, 0, 0);

/// A home folder of its own, and a folder in the `PATH` for other programs.
struct Computer {
    dir: tempfile::TempDir,
    cli: ManagedCli,
}

impl Computer {
    fn new() -> Result<Self, Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("home"))?;
        fs::create_dir(dir.path().join("bin"))?;
        let cli = ManagedCli::new(&dir.path().join("home"), &dir.path().join("state"));
        Ok(Self { dir, cli })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The app's `PATH` has `bin`, the terminal's also the folders `terminal`.
    fn folders(&self, terminal: &[&str]) -> Folders<impl Fn() -> Option<Vec<PathBuf>> + use<>> {
        let bin = vec![self.path("bin")];
        let terminal: Vec<_> = terminal.iter().map(|name| self.path(name)).collect();
        Folders {
            known: bin.clone(),
            process: bin,
            terminal: move || Some(terminal.clone()),
        }
    }

    fn look(&self, terminal: &[&str]) -> CliReport {
        self.cli
            .look_in(&self.folders(terminal), OsStr::new("/usr/bin/zsh"))
    }

    fn install(
        &self,
        fetch: impl FnOnce(&Package, &Path) -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        self.cli.install_with(
            &self.folders(&[]),
            &VERSION,
            false,
            |_| Ok(release(true)),
            fetch,
        )
    }

    fn install_5_0_0(&self) -> Result<(), UpdateError> {
        self.install(|_, archive| write_archive(archive, "5.0.0"))
    }

    /// Every file and folder there is.
    fn files(&self) -> Result<Vec<PathBuf>, Box<dyn Error>> {
        let mut found = Vec::new();
        let mut open = vec![self.dir.path().to_path_buf()];
        while let Some(dir) = open.pop() {
            for entry in fs::read_dir(dir)? {
                let path = entry?.path();
                if path.is_dir() {
                    open.push(path.clone());
                }
                found.push(path);
            }
        }
        found.sort();
        Ok(found)
    }
}

/// A release with the package of this computer (when `cresocli` is released for it).
fn release(with_package: bool) -> Release {
    let name = format!("cresocli-5.0.0-{}.tar.gz", platform().unwrap_or("none"));
    let asset = |name: String| Asset {
        url: format!("https://github.com/{name}"),
        name,
        size: 10,
    };
    let assets = [asset(format!("{name}.sha256")), asset(name)];
    Release {
        version: VERSION,
        page_url: String::from("https://github.com/cresohq/cresoedit/releases/tag/v5.0.0"),
        assets: assets.into_iter().filter(|_| with_package).collect(),
    }
}

/// Puts a `cresocli` that reports `version` at `path`, as the user would.
fn write_program(path: &Path, version: &str) -> TestResult {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, format!("#!/bin/sh\necho 'cresocli {version}'\n"))?;
    fs::set_permissions(path, Permissions::from_mode(0o755))?;
    Ok(())
}

#[test]
fn installs_and_removes_only_its_own_file() -> TestResult {
    let computer = Computer::new()?;
    assert_eq!(computer.look(&[]), CliReport::default());
    computer.install_5_0_0()?;
    let program = computer.path("home/.local/bin/cresocli");
    let report = computer.look(&["home/.local/bin"]);
    assert_eq!(
        report,
        CliReport {
            cli: Some(FoundCli {
                path: program.clone(),
                version: Some(VERSION),
                by_app: true,
            }),
            path_hint: None,
        }
    );
    // `cresocli update` takes care of it.
    let real = program.canonicalize()?;
    assert_eq!(
        CliInstall::detect(&program, None),
        CliInstall::Standalone(real.clone())
    );
    // It puts a new file there, which is still the app's.
    let new = computer.path("home/.local/bin/new");
    write_program(&new, "5.1.0")?;
    computer
        .cli
        .keep_ours(&real, || Ok(fs::rename(new, &program)?))?;
    let updated = computer.look(&[]).cli.ok_or("not found")?;
    assert_eq!(updated.version, Some(Version::new(5, 1, 0)));
    assert!(updated.by_app);

    fs::write(computer.path("home/.local/bin/other"), "")?;
    fs::write(computer.path("state/chats"), "")?;
    assert!(computer.cli.remove()?);
    assert_eq!(computer.look(&[]), CliReport::default());
    assert!(computer.path("home/.local/bin/other").exists());
    assert!(computer.path("state/chats").exists());
    Ok(())
}

#[test]
fn finds_every_other_installation_and_leaves_it_alone() -> TestResult {
    // By hand in the app's folder, in the app's PATH, and only in the terminal's PATH.
    for place in ["home/.local/bin", "bin", "only-in-terminal"] {
        let computer = Computer::new()?;
        let path = computer.path(place).join("cresocli");
        write_program(&path, "4.7.0")?;
        let found = computer.look(&["only-in-terminal"]).cli;
        assert_eq!(
            found,
            Some(FoundCli {
                path: path.clone(),
                version: Some(Version::new(4, 7, 0)),
                by_app: false,
            }),
            "{place}"
        );
        let before = computer.files()?;
        let result = computer.cli.install_with(
            &computer.folders(&["only-in-terminal"]),
            &VERSION,
            false,
            |_| Err(UpdateError::RateLimited),
            |_, _| Ok(()),
        );
        assert!(
            matches!(&result, Err(UpdateError::CliExists(found)) if *found == path),
            "{place}: {result:?}"
        );
        assert!(!computer.cli.remove()?, "{place}");
        let update = computer.cli.keep_ours(&path.canonicalize()?, || Ok(()));
        assert!(update.is_ok(), "{place}: {update:?}");
        assert_eq!(computer.files()?, before, "{place}");
    }
    Ok(())
}

#[test]
fn a_file_the_user_put_there_later_is_not_the_apps() -> TestResult {
    let computer = Computer::new()?;
    computer.install_5_0_0()?;
    let program = computer.cli.program();
    fs::remove_file(program)?;
    assert_eq!(computer.look(&[]).cli, None);
    write_program(program, "5.0.0")?;
    assert!(computer.look(&[]).cli.is_some_and(|cli| !cli.by_app));
    computer.cli.remove()?;
    assert!(program.exists());

    // Not even when the app did not look in between.
    fs::remove_file(program)?;
    computer.look(&[]);
    computer.install_5_0_0()?;
    write_program(program, "5.0.1")?;
    assert!(computer.look(&[]).cli.is_some_and(|cli| !cli.by_app));
    assert!(!computer.cli.remove()?);
    assert!(program.exists());

    // Neither is a link in place of the app's file, even one that leads nowhere.
    fs::remove_file(program)?;
    computer.look(&[]);
    computer.install_5_0_0()?;
    fs::remove_file(program)?;
    symlink("/no/such/cresocli", program)?;
    let found = computer.look(&[]).cli.ok_or("not found")?;
    assert_eq!((found.version, found.by_app), (None, false));
    Ok(())
}

#[test]
fn says_how_to_reach_a_folder_the_terminal_does_not_know() -> TestResult {
    let computer = Computer::new()?;
    computer.install_5_0_0()?;
    let hint = computer.look(&["bin"]).path_hint;
    let line = PathLine::for_shell(OsStr::new("zsh"), true);
    assert_eq!(hint, Some(PathHint::Line(line)));
    assert_eq!(line.file, "~/.zshrc");
    assert_eq!(computer.look(&["home/.local/bin"]).path_hint, None);
    // Whoever has it elsewhere needs no advice about this folder.
    computer.cli.remove()?;
    write_program(&computer.path("bin/cresocli"), "5.0.0")?;
    assert_eq!(computer.look(&[]).path_hint, None);

    let bash = if cfg!(target_os = "macos") {
        "~/.bash_profile"
    } else {
        "~/.bashrc"
    };
    for (shell, file, start) in [
        ("/bin/zsh", "~/.zshrc", "export PATH="),
        ("bash", bash, "export PATH="),
        (
            "/usr/bin/fish",
            "~/.config/fish/config.fish",
            "fish_add_path",
        ),
        ("/bin/dash", "~/.profile", "export PATH="),
    ] {
        let hint = PathLine::for_shell(OsStr::new(shell), true);
        assert_eq!(hint.file, file, "{shell}");
        assert!(hint.line.starts_with(start), "{shell}: {}", hint.line);
        assert!(hint.line.contains(FOLDER), "{shell}: {}", hint.line);
    }
    Ok(())
}

/// Whether an error is the expected one.
type Expected = fn(&UpdateError) -> bool;
type Fetch = fn(&Package, &Path) -> Result<(), UpdateError>;

#[test]
fn a_failed_installation_changes_nothing() -> TestResult {
    let offline = || UpdateError::Io(io::ErrorKind::NotConnected.into());
    let releases: [(&str, Result<Release, UpdateError>, Expected); 3] = [
        ("offline", Err(offline()), |err| {
            matches!(err, UpdateError::Io(_))
        }),
        ("no release", Err(UpdateError::NoPackage), |err| {
            matches!(err, UpdateError::NoPackage)
        }),
        ("no package", Ok(release(false)), |err| {
            matches!(err, UpdateError::NoPackage)
        }),
    ];
    for (name, release, expected) in releases {
        let computer = Computer::new()?;
        let before = computer.files()?;
        let fetched = Cell::new(false);
        let result = computer.cli.install_with(
            &computer.folders(&[]),
            &VERSION,
            false,
            |_| release,
            |_, _| {
                fetched.set(true);
                Ok(())
            },
        );
        assert!(result.as_ref().is_err_and(expected), "{name}: {result:?}");
        assert!(!fetched.get(), "{name}");
        assert_eq!(computer.files()?, before, "{name}");
    }

    let downloads: [(&str, Fetch, Expected); 4] = [
        (
            "connection lost",
            |_, _| Err(io::Error::from(io::ErrorKind::TimedOut).into()),
            |err| matches!(err, UpdateError::Io(_)),
        ),
        (
            "wrong checksum",
            |_, _| Err(UpdateError::ChecksumMismatch),
            |err| matches!(err, UpdateError::ChecksumMismatch),
        ),
        (
            "wrong version",
            |_, archive| write_archive(archive, "4.0.0"),
            |err| matches!(err, UpdateError::Archive(_)),
        ),
        (
            "no archive",
            |_, archive| Ok(fs::write(archive, "not an archive")?),
            |err| matches!(err, UpdateError::Archive(_)),
        ),
    ];
    for (name, fetch, expected) in downloads {
        let computer = Computer::new()?;
        let before = computer.files()?;
        let result = computer.install(fetch);
        assert!(result.as_ref().is_err_and(expected), "{name}: {result:?}");
        assert_eq!(computer.files()?, before, "{name}");
    }
    Ok(())
}

#[test]
fn a_file_that_appears_during_the_download_stays() -> TestResult {
    let computer = Computer::new()?;
    let program = computer.cli.program();
    let result = computer.install(|_, archive| {
        fs::write(program, "of somebody else")?;
        write_archive(archive, "5.0.0")
    });
    assert!(
        matches!(result, Err(UpdateError::CliExists(_))),
        "{result:?}"
    );
    assert_eq!(fs::read_to_string(program)?, "of somebody else");
    assert!(!computer.cli.is_ours());
    Ok(())
}

#[test]
fn a_folder_without_write_permission_is_named() -> TestResult {
    for locked in ["home", "home/.local/bin"] {
        let computer = Computer::new()?;
        let folder = computer.path(locked);
        fs::create_dir_all(&folder)?;
        fs::set_permissions(&folder, Permissions::from_mode(0o555))?;
        if fs::write(folder.join("probe"), "").is_ok() {
            // Root may write anywhere.
            return Ok(());
        }
        let before = computer.files()?;
        let fetched = Cell::new(false);
        let result = computer.install(|_, _| {
            fetched.set(true);
            Ok(())
        });
        assert!(
            matches!(&result, Err(UpdateError::NotWritable(dir)) if *dir == computer.path(locked)),
            "{locked}: {result:?}"
        );
        assert!(!fetched.get(), "{locked}");
        assert_eq!(computer.files()?, before, "{locked}");
        fs::set_permissions(&folder, Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[test]
fn an_installation_that_cannot_be_recorded_is_taken_back() -> TestResult {
    let computer = Computer::new()?;
    // A file where the folder of the record belongs.
    fs::write(computer.path("state"), "")?;
    let before = computer.files()?;
    assert!(computer.install_5_0_0().is_err());
    assert_eq!(computer.files()?, before);
    Ok(())
}

#[test]
fn a_shell_that_does_not_answer_leaves_the_decision_to_the_user() -> TestResult {
    let computer = Computer::new()?;
    let folders = Folders {
        known: Vec::new(),
        process: Vec::new(),
        terminal: || None,
    };
    let install = |anyway| {
        computer.cli.install_with(
            &folders,
            &VERSION,
            anyway,
            |_| Ok(release(true)),
            |_, archive| write_archive(archive, "5.0.0"),
        )
    };
    let before = computer.files()?;
    let result = install(false);
    assert!(
        matches!(result, Err(UpdateError::PathUnknown)),
        "{result:?}"
    );
    assert_eq!(computer.files()?, before);
    install(true)?;
    let report = computer.cli.look_in(&folders, OsStr::new("zsh"));
    let line = PathLine::for_shell(OsStr::new("zsh"), false);
    assert_eq!(report.path_hint, Some(PathHint::Line(line)));
    Ok(())
}

#[test]
fn a_copy_replaces_nothing_either() -> TestResult {
    let dir = tempfile::tempdir()?;
    let (new, place) = (dir.path().join("new"), dir.path().join("place"));
    fs::write(&new, "program")?;
    copy_new(&new, &place)?;
    assert!(is_program(&place));
    fs::write(&place, "of somebody else")?;
    let again = copy_new(&new, &place).map_err(|err| err.kind());
    assert_eq!(again, Err(io::ErrorKind::AlreadyExists));
    assert_eq!(fs::read_to_string(&place)?, "of somebody else");
    Ok(())
}

#[test]
fn the_path_entry_the_app_added_goes_with_the_program() -> TestResult {
    use creso_setup::{FileRegistry, Value};

    let computer = Computer::new()?;
    let folder = computer.path("home/.local/bin").display().to_string();
    let path = |registry: &FileRegistry| -> Result<Option<Value>, Box<dyn Error>> {
        Ok(registry.get("Environment", "Path")?)
    };
    let own = Value::ExpandSz(String::from(r"%USERPROFILE%\bin;C:\Tools"));
    let mut registry = FileRegistry::open(&computer.path("registry.json"))?;
    registry.set("Environment", "Path", &own)?;
    // Twice: the second click changes nothing.
    for _ in 0..2 {
        computer.cli.add_to_path_in(&mut registry)?;
        let expected = format!(r"%USERPROFILE%\bin;C:\Tools;{folder}");
        assert_eq!(path(&registry)?, Some(Value::ExpandSz(expected)));
    }
    computer.cli.remove_from_path_in(&mut registry)?;
    assert_eq!(path(&registry)?, Some(own));

    // An entry of the user stays.
    let users = Value::Sz(folder);
    registry.set("Environment", "Path", &users)?;
    computer.cli.add_to_path_in(&mut registry)?;
    computer.cli.remove_from_path_in(&mut registry)?;
    assert_eq!(path(&registry)?, Some(users));
    Ok(())
}

#[test]
fn a_removal_that_fails_leaves_the_program_and_its_path_entry() -> TestResult {
    let refused = || Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
    let computer = Computer::new()?;
    computer.install_5_0_0()?;
    let before = computer.files()?;

    // The registry refuses.
    assert!(computer.cli.remove_with(refused).is_err());
    assert_eq!(computer.files()?, before);
    assert!(computer.cli.is_ours());

    // The program cannot be moved: its entry is not touched.
    let folder = computer.path("home/.local/bin");
    fs::set_permissions(&folder, Permissions::from_mode(0o555))?;
    if fs::write(folder.join("probe"), "").is_err() {
        let asked = Cell::new(false);
        let result = computer.cli.remove_with(|| {
            asked.set(true);
            Ok(())
        });
        assert!(
            matches!(&result, Err(UpdateError::NotWritable(dir)) if *dir == folder),
            "{result:?}"
        );
        assert!(!asked.get());
    }
    fs::set_permissions(&folder, Permissions::from_mode(0o755))?;

    computer.cli.remove_with(|| Ok(()))?;
    assert!(!folder.exists());
    Ok(())
}
