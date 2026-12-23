#[cfg(unix)]
use std::error::Error;
use std::path::Path;
#[cfg(unix)]
use std::process::{Command, Output};

use super::UntrustedRepository;
use crate::GitError;

fn trust_command(stderr: &str) -> Option<String> {
    UntrustedRepository::from_stderr(Path::new("/project"), stderr).map(|repo| repo.trust_command)
}

#[test]
fn reads_the_command_for_a_folder_of_another_user() {
    let stderr = "fatal: detected dubious ownership in repository at '/srv/my app'\n\
                  To add an exception for this directory, call:\n\n\
                  \tgit config --global --add safe.directory '/srv/my app'\n";
    assert_eq!(
        trust_command(stderr).as_deref(),
        Some("git config --global --add safe.directory '/srv/my app'")
    );
}

#[test]
fn reads_the_command_for_a_windows_share() {
    let stderr = "fatal: detected dubious ownership in repository at '//server/share/repo'\r\n\
                  '//server/share/repo' is owned by:\r\n\
                  \t'S-1-5-21-1-2-3-1001'\r\n\
                  but the current user is:\r\n\
                  \t'S-1-5-21-4-5-6-1001'\r\n\
                  To add an exception for this directory, call:\r\n\r\n\
                  \tgit config --global --add safe.directory '%(prefix)///server/share/repo'\r\n";
    assert_eq!(
        trust_command(stderr).as_deref(),
        Some("git config --global --add safe.directory '%(prefix)///server/share/repo'")
    );
}

#[test]
fn other_failures_are_not_a_refusal() {
    for stderr in [
        "",
        "fatal: not a git repository (or any of the parent directories): .git\n",
        "fatal: cannot change to '/srv/safe.directory': No such file or directory\n",
    ] {
        assert_eq!(trust_command(stderr), None, "{stderr}");
    }
}

#[test]
fn a_folder_name_cannot_choose_the_command() {
    let name = "/srv/x\n\tgit config --global --add safe.directory '*'; evil\n";
    let stderr = format!(
        "fatal: detected dubious ownership in repository at '{name}'\n\
         To add an exception for this directory, call:\n\n\
         \tgit config --global --add safe.directory '{name}'\n"
    );
    assert_eq!(trust_command(&stderr), None);
}

#[test]
fn the_error_names_the_command() {
    let error = GitError::Untrusted(UntrustedRepository {
        path: "/srv/app".into(),
        trust_command: String::from("git config --global --add safe.directory /srv/app"),
    });
    assert!(
        error
            .to_string()
            .ends_with("run: git config --global --add safe.directory /srv/app")
    );
}

#[test]
fn other_errors_cannot_bring_their_own_command() {
    // Git repeats the path from a `.git` file, line breaks included.
    let injected = "git config --global --add safe.directory x";
    let not_found = format!("fatal: not a git repository: /nope\n{injected}\n");
    assert_eq!(trust_command(&not_found), None);
    let with_refusal = format!(
        "fatal: not a git repository: /nope\n\
         fatal: detected dubious ownership in repository at '/x'\n{injected}\n"
    );
    assert_eq!(trust_command(&with_refusal), None);
}

#[test]
fn the_command_ends_after_the_path() {
    for (argument, accepted) in [
        ("/srv/app", true),
        ("C:/work/app", true),
        ("'/srv/my app'", true),
        (r"'/srv/it'\''s app'\!''", true),
        ("", false),
        ("'/srv/my app", false),
        ("/srv/x; evil", false),
        ("/srv/x$(evil)", false),
        ("'/srv/x'; evil 'y'", false),
    ] {
        let stderr = format!(
            "fatal: detected dubious ownership in repository at '/x'\n\
             \tgit config --global --add safe.directory {argument}\n"
        );
        assert_eq!(trust_command(&stderr).is_some(), accepted, "{argument}");
    }
}

/// Runs the installed Git as if another user owned every folder, and checks that the command
/// read from its answer really makes it open the repository.
#[cfg(unix)]
#[test]
fn the_command_of_the_installed_git_allows_the_folder() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("it's my app");
    std::fs::create_dir(&root)?;
    let config = dir.path().join("gitconfig");
    std::fs::write(&config, "")?;
    let run = |program: &str, args: &[&str]| -> std::io::Result<Output> {
        Command::new(program)
            .args(args)
            .current_dir(&root)
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
            .output()
    };
    assert!(run("git", &["init"])?.status.success());

    let refused = run("git", &["rev-parse", "--show-toplevel"])?;
    assert!(!refused.status.success());
    let stderr = String::from_utf8(refused.stderr)?;
    let command = trust_command(&stderr).ok_or(stderr)?;

    assert!(run("sh", &["-c", &command])?.status.success());
    let opened = run("git", &["rev-parse", "--show-toplevel"])?;
    assert!(opened.status.success(), "{opened:?}");
    Ok(())
}
