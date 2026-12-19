use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use super::{
    COMMAND_URL_PREFIX, ShellCommandError, admin_applescript, applescript_string, install, script,
    sh_quote, uninstall,
};
use crate::LaunchRequest;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn no_admin(shell: &str) -> Result<(), ShellCommandError> {
    Err(ShellCommandError::Admin(format!("unexpected: {shell}")))
}

/// Runs the script in `cwd` with `args`, printing the URL instead of calling `open`.
fn command_url(cwd: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let text = script();
    let (body, open_line) = text
        .rsplit_once("exec /usr/bin/open")
        .ok_or("the script ends with `open`")?;
    assert!(open_line.contains(super::MACOS_BUNDLE_ID));
    // Never find (and start) the installed app, even when an argument is an option.
    let body = body
        .replace("/usr/bin/osascript ", "/usr/bin/false ")
        .replace("/usr/bin/mdfind ", "/usr/bin/false ");
    let output = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("{body}printf '%s' \"$url\""))
        .arg("cresoedit")
        .args(args)
        .current_dir(cwd)
        .env("PWD", cwd)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(String::from_utf8(output.stdout)?)
}

#[test]
fn the_script_hands_every_argument_to_the_app() -> TestResult {
    let temp = tempfile::tempdir()?;
    let cwd = temp.path().join("my 'dir' ä");
    fs::create_dir(&cwd)?;
    let url = command_url(
        &cwd,
        &[
            ".",
            "a b.txt",
            "--",
            "-x",
            "../o\"ther",
            "%41&arg=x",
            "ünï.md",
        ],
    )?;
    assert!(url.starts_with(COMMAND_URL_PREFIX));
    assert!(!url.contains(' '));
    assert_eq!(
        LaunchRequest::from_urls(&[url]).paths,
        vec![
            cwd.clone(),
            cwd.join("a b.txt"),
            cwd.join("-x"),
            temp.path().join("o\"ther"),
            cwd.join("%41&arg=x"),
            cwd.join("ünï.md"),
        ]
    );
    Ok(())
}

/// A fake system for the script: `osascript`, `mdfind`, and `open` replaced by stubs.
struct FakeMac {
    dir: tempfile::TempDir,
}

impl FakeMac {
    /// Launch Services and Spotlight know no app; `open` prints its arguments.
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let fake = Self {
            dir: tempfile::tempdir()?,
        };
        fake.launch_services(None)?;
        fake.spotlight(&[])?;
        fake.stub("open", r#"printf 'open:'; printf ' [%s]' "$@""#)?;
        Ok(fake)
    }

    /// `osascript` prints `app`, or fails without one.
    fn launch_services(&self, app: Option<&str>) -> std::io::Result<()> {
        let body = app.map_or_else(
            || "echo 'execution error' >&2; exit 1".to_owned(),
            |app| format!(r"printf '%s\n' {}", sh_quote(app)),
        );
        self.stub("osascript", &body)
    }

    /// `mdfind` prints `apps`, one per line.
    fn spotlight(&self, apps: &[&str]) -> std::io::Result<()> {
        let body: Vec<String> = apps
            .iter()
            .map(|app| format!(r"printf '%s\n' {}", sh_quote(app)))
            .collect();
        self.stub("mdfind", &body.join("\n"))
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn stub(&self, name: &str, body: &str) -> std::io::Result<()> {
        executable(&self.path(name), &format!("#!/bin/sh\n{body}\n"))
    }

    /// An app bundle whose binary prints its arguments and exits with 3.
    fn app(&self, name: &str) -> Result<String, Box<dyn std::error::Error>> {
        let app = self.path(name);
        fs::create_dir_all(app.join("Contents/MacOS"))?;
        executable(
            &app.join("Contents/MacOS/cresoedit"),
            "#!/bin/sh\nprintf 'binary:'; printf ' [%s]' \"$@\"; exit 3\n",
        )?;
        Ok(app.to_string_lossy().into_owned())
    }

    /// Runs the script with `args`, calling the stubs instead of the system's tools.
    fn run(&self, args: &[&str]) -> Result<std::process::Output, Box<dyn std::error::Error>> {
        let mut text = script();
        for tool in ["osascript", "mdfind", "open"] {
            let stub = sh_quote(&self.path(tool).to_string_lossy());
            text = text.replace(&format!("/usr/bin/{tool} "), &format!("{stub} "));
        }
        let command = self.path("cresoedit");
        executable(&command, &text)?;
        Ok(Command::new(&command)
            .args(args)
            .current_dir(self.dir.path())
            .output()?)
    }
}

fn executable(path: &Path, text: &str) -> std::io::Result<()> {
    fs::write(path, text)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn options_go_to_the_apps_binary() -> TestResult {
    let fake = FakeMac::new()?;
    let app = fake.app("CresoEdit.app")?;
    fake.launch_services(Some(&format!("{app}/")))?;
    for (args, expected) in [
        (&["--help"][..], "binary: [--help]"),
        (&["-V"][..], "binary: [-V]"),
        (
            &["a.txt", "--bogus", "b"][..],
            "binary: [a.txt] [--bogus] [b]",
        ),
        (&["-"][..], "binary: [-]"),
    ] {
        let output = fake.run(args)?;
        assert_eq!(stdout(&output), expected);
        // The binary's exit code is the command's.
        assert_eq!(output.status.code(), Some(3));
    }
    Ok(())
}

#[test]
fn paths_and_arguments_after_a_double_dash_still_go_through_open() -> TestResult {
    let fake = FakeMac::new()?;
    let app = fake.app("CresoEdit.app")?;
    fake.launch_services(Some(&app))?;
    let expected = format!(
        "open: [-b] [{}] [{COMMAND_URL_PREFIX}",
        super::MACOS_BUNDLE_ID
    );
    for args in [&["a.txt"][..], &["--", "-x"][..], &[][..]] {
        let output = fake.run(args)?;
        assert!(output.status.success(), "{output:?}");
        assert!(stdout(&output).starts_with(&expected), "{output:?}");
    }
    Ok(())
}

#[test]
fn spotlight_finds_the_app_when_launch_services_does_not() -> TestResult {
    let fake = FakeMac::new()?;
    let trashed = fake.app(".Trash/CresoEdit.app")?;
    let found = fake.app("Apps/CresoEdit.app")?;
    let broken = fake.path("Broken.app").to_string_lossy().into_owned();
    fake.spotlight(&[&broken, &trashed, &found])?;
    let output = fake.run(&["--version"])?;
    assert_eq!(stdout(&output), "binary: [--version]");

    // A Launch Services answer without a binary falls back to Spotlight too.
    fake.launch_services(Some(&broken))?;
    let output = fake.run(&["-h"])?;
    assert_eq!(stdout(&output), "binary: [-h]");
    Ok(())
}

#[test]
fn a_missing_app_is_an_error() -> TestResult {
    let fake = FakeMac::new()?;
    fake.launch_services(Some("/nowhere/CresoEdit.app"))?;
    fake.spotlight(&["/gone/CresoEdit.app"])?;
    let output = fake.run(&["--help"])?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "cresoedit: CresoEdit.app was not found.\n"
    );
    Ok(())
}

#[test]
fn the_script_without_arguments_only_names_its_folder() -> TestResult {
    let temp = tempfile::tempdir()?;
    let url = command_url(temp.path(), &[])?;
    assert!(url.contains("cwd=%"));
    assert!(!url.contains("arg="));
    assert_eq!(
        LaunchRequest::from_urls(&[url]).paths,
        Vec::<std::path::PathBuf>::new()
    );
    Ok(())
}

#[test]
fn install_writes_an_executable_command_and_replaces_its_own() -> TestResult {
    let temp = tempfile::tempdir()?;
    let target = temp.path().join("cresoedit");
    install(&target, no_admin)?;
    assert_eq!(fs::read_to_string(&target)?, script());
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o755);

    fs::write(&target, format!("{}\n# older version", script()))?;
    install(&target, no_admin)?;
    assert_eq!(fs::read_to_string(&target)?, script());
    // No temporary files are left next to it.
    assert_eq!(fs::read_dir(temp.path())?.count(), 1);
    Ok(())
}

#[test]
fn foreign_files_are_left_alone() -> TestResult {
    let temp = tempfile::tempdir()?;
    let target = temp.path().join("cresoedit");
    fs::write(&target, "#!/bin/sh\necho mine\n")?;
    assert!(matches!(
        install(&target, no_admin),
        Err(ShellCommandError::Foreign(_))
    ));
    assert!(matches!(
        uninstall(&target, no_admin),
        Err(ShellCommandError::Foreign(_))
    ));
    assert_eq!(fs::read_to_string(&target)?, "#!/bin/sh\necho mine\n");

    let dangling = temp.path().join("dangling");
    symlink(temp.path().join("gone"), &dangling)?;
    assert!(matches!(
        install(&dangling, no_admin),
        Err(ShellCommandError::Foreign(_))
    ));
    Ok(())
}

#[test]
fn uninstall_removes_only_an_installed_command() -> TestResult {
    let temp = tempfile::tempdir()?;
    let target = temp.path().join("cresoedit");
    assert!(!uninstall(&target, no_admin)?);
    install(&target, no_admin)?;
    assert!(uninstall(&target, no_admin)?);
    assert!(!target.exists());
    Ok(())
}

#[test]
fn a_folder_without_write_access_asks_for_admin_rights() -> TestResult {
    let temp = tempfile::tempdir()?;
    let target = temp.path().join("missing-folder").join("cresoedit");
    let asked = RefCell::new(String::new());
    install(&target, |shell| {
        asked.replace(shell.to_owned());
        Ok(())
    })?;
    let shell = asked.into_inner();
    assert!(shell.starts_with("/bin/mkdir -p '"), "{shell}");
    assert!(shell.contains("/usr/bin/install -m 755 '"), "{shell}");
    assert!(
        shell.ends_with(&sh_quote(&target.to_string_lossy())),
        "{shell}"
    );

    assert!(matches!(
        install(&target, |_| Err(ShellCommandError::Cancelled)),
        Err(ShellCommandError::Cancelled)
    ));
    Ok(())
}

#[test]
fn quoting_keeps_shell_and_applescript_text_intact() {
    assert_eq!(sh_quote("a b"), "'a b'");
    assert_eq!(sh_quote("it's"), r"'it'\''s'");
    assert_eq!(
        applescript_string(r#"say "hi" \o/"#),
        r#""say \"hi\" \\o/""#
    );
    let script = admin_applescript("/bin/rm -f '/usr/local/bin/cresoedit'");
    assert!(script.starts_with(r#"do shell script "/bin/rm -f '/usr/local/bin/cresoedit'" "#));
    assert!(script.ends_with("with administrator privileges"));
}

#[test]
fn an_up_to_date_command_needs_no_admin_rights() -> TestResult {
    let temp = tempfile::tempdir()?;
    let target = temp.path().join("cresoedit");
    install(&target, no_admin)?;
    install(&target, |_| Err(ShellCommandError::Cancelled))?;
    assert_eq!(fs::read_to_string(&target)?, script());
    Ok(())
}
