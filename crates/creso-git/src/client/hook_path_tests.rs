//! Git hooks find tools from the appended install folders under a bare launcher `PATH` (#189).
//!
//! The test binary re-runs itself with a cleared environment (`PATH=/usr/bin:/bin`, `HOME` in a
//! temp dir), like an app started from Finder or a desktop launcher. The hook calls a tool that
//! only exists in `$HOME/bin`, one of the folders [`creso_core::search_path`] appends.
#![cfg(unix)]

use std::env;
use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::tempdir;

use super::GitRepo;
use super::test_support::commit;

const CHILD_REPO_VAR: &str = "CRESO_HOOK_PATH_TEST_REPO";
const CHILD_TEST: &str = "client::hook_path_tests::commit_in_child_process";
const BARE_PATH: &str = "/usr/bin:/bin";
const PROBE: &str = "creso-hook-path-probe";

fn git(dir: &Path, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !output.status.success() {
        return Err(format!("git {args:?} failed: {output:?}").into());
    }
    Ok(output)
}

fn write_executable(path: &Path, script: &str) -> Result<(), Box<dyn Error>> {
    fs::write(path, script)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// Commits through [`GitRepo`] when started by [`hook_finds_tool_in_appended_folder`].
#[test]
fn commit_in_child_process() -> Result<(), Box<dyn Error>> {
    let Some(repo) = env::var_os(CHILD_REPO_VAR) else {
        return Ok(());
    };
    commit(
        &GitRepo::discover(Path::new(&repo))?,
        "Commit through a hook",
    )?;
    Ok(())
}

#[test]
fn hook_finds_tool_in_appended_folder() -> Result<(), Box<dyn Error>> {
    // The bare PATH must find `git` itself (not the case on e.g. NixOS).
    if !["/usr/bin/git", "/bin/git"]
        .iter()
        .any(|git| Path::new(git).is_file())
    {
        return Ok(());
    }
    let temp = tempdir()?;
    let home = temp.path().join("home");
    let root = temp.path().join("repo");
    fs::create_dir_all(home.join("bin"))?;
    fs::create_dir_all(&root)?;
    write_executable(&home.join("bin").join(PROBE), "#!/bin/sh\nexit 0\n")?;

    git(&root, &["init", "-b", "main"])?;
    git(&root, &["config", "user.name", "Creso Test"])?;
    git(&root, &["config", "user.email", "test@cresoedit.dev"])?;
    git(&root, &["config", "commit.gpgsign", "false"])?;
    git(&root, &["config", "core.hooksPath", ".git/hooks"])?;
    fs::create_dir_all(root.join(".git/hooks"))?;
    write_executable(
        &root.join(".git/hooks/pre-commit"),
        &format!("#!/bin/sh\n{PROBE}\n"),
    )?;
    fs::write(root.join("file.txt"), "content\n")?;
    git(&root, &["add", "file.txt"])?;

    // Control: plain `git` with the bare PATH cannot run the hook's tool.
    let bare = Command::new("git")
        .env_clear()
        .env("PATH", BARE_PATH)
        .env("HOME", &home)
        .arg("-C")
        .arg(&root)
        .args(["commit", "-m", "bare"])
        .output()?;
    assert!(
        !bare.status.success(),
        "bare PATH commit unexpectedly passed"
    );

    let child = Command::new(env::current_exe()?)
        .env_clear()
        .env("PATH", BARE_PATH)
        .env("HOME", &home)
        .env(CHILD_REPO_VAR, &root)
        .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .output()?;
    assert!(child.status.success(), "child commit failed: {child:?}");

    let log = git(&root, &["log", "--format=%s"])?;
    assert_eq!(
        String::from_utf8(log.stdout)?.trim(),
        "Commit through a hook"
    );
    Ok(())
}
