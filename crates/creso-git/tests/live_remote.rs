//! Git on a real SSH host.
//!
//! Runs only when `CRESO_SSH_TEST_HOST` names a host with Git that logs in without prompts;
//! `CRESO_SSH_CONFIG` may point at a dedicated client configuration.

use std::error::Error;
use std::sync::atomic::AtomicBool;

use creso_git::{CommitOptions, GitRepo};
use creso_ssh::{Connection, Runner, encode, ops};

#[test]
fn status_stage_and_commit_run_on_the_host() -> Result<(), Box<dyn Error>> {
    let Ok(host) = std::env::var("CRESO_SSH_TEST_HOST") else {
        return Ok(());
    };
    let connection = Connection::connect(&host, None, &AtomicBool::new(false))?;
    let dir = connection
        .run("cd \"$(mktemp -d)\" && pwd -P", None)?
        .into_success()?;
    let dir = String::from_utf8(dir.stdout)?.trim().to_owned();
    connection
        .run(
            &format!(
                "cd '{dir}' && git init -q && git config user.name Test && git config user.email t@example.com"
            ),
            None,
        )?
        .into_success()?;
    let root = encode(&host, &dir);
    ops::write(&root.join("README.md"), b"# remote\n")?;

    let repo = GitRepo::discover(&root)?;
    assert!(
        creso_ssh::is_remote(repo.root()),
        "{}",
        repo.root().display()
    );
    let status = repo.status()?;
    assert_eq!(status.untracked.len(), 1);
    repo.stage_file("README.md")?;
    repo.commit_with_options(&CommitOptions {
        message: "Initial commit".into(),
        ..CommitOptions::default()
    })?;
    let status = repo.status()?;
    assert!(status.untracked.is_empty() && status.staged.is_empty());
    assert_eq!(
        repo.relative_path(&root.join("README.md")).as_deref(),
        Some("README.md")
    );

    connection.run(&format!("rm -rf '{dir}'"), None)?;
    connection.close();
    let err = repo
        .status()
        .err()
        .ok_or("Git must fail once disconnected")?;
    assert!(err.to_string().contains("not connected"), "{err}");
    Ok(())
}
