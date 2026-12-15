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
            "-n",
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
