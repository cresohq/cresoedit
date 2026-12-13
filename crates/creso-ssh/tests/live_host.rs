//! End-to-end checks against a real SSH host.
//!
//! Runs only when `CRESO_SSH_TEST_HOST` names a host that logs in without prompts (key or
//! `ssh-agent`); `CRESO_SSH_CONFIG` may point at a dedicated client configuration. Without
//! the variable the test returns early, so the regular test run needs no SSH server.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use creso_ssh::search::SearchQuery;
use creso_ssh::{Connection, Runner, SshError, encode, ops};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn edits_files_on_a_live_host_and_survives_a_disconnect_during_save() -> TestResult {
    let Ok(host) = std::env::var("CRESO_SSH_TEST_HOST") else {
        return Ok(());
    };
    let cancel = AtomicBool::new(false);
    let connection = Connection::connect(&host, None, &cancel)?;
    let info = connection.info();
    assert_ne!(info.identity(), "");
    assert!(info.home.starts_with('/'));

    let dir = connection.run("mktemp -d", None)?.into_success()?;
    let dir = String::from_utf8(dir.stdout)?.trim().to_owned();
    let root = encode(&host, &dir);
    let file = root.join("src").join("main.rs");
    connection
        .run(&format!("mkdir -p '{dir}/src'"), None)?
        .into_success()?;

    ops::write(&file, b"fn main() {}\n")?;
    assert_eq!(ops::read(&file)?, b"fn main() {}\n");
    let entries = ops::list_dir(&root)?;
    assert!(entries.iter().any(|entry| entry.name == "src"));
    let files = ops::list_files(&root, 100, true)?;
    assert_eq!(files, std::slice::from_ref(&file));
    let hits = ops::search(
        &root,
        &SearchQuery {
            pattern: "main".into(),
            regex: false,
            case_sensitive: true,
            whole_word: false,
            respect_gitignore: true,
            max_lines: 10,
        },
    )?;
    assert_eq!(
        hits.first().map(|(path, hit)| (path, hit.line)),
        Some((&file, 1))
    );

    // Disconnect while a large save is on its way: the file must keep its old content.
    let big = vec![b'x'; 128 * 1024 * 1024];
    let saving = {
        let file = file.clone();
        thread::spawn(move || ops::write(&file, &big))
    };
    thread::sleep(Duration::from_millis(40));
    connection.close();
    let result = saving.join().map_err(|_| "save thread panicked")?;
    let err = ops::read(&file)
        .err()
        .ok_or("reads must fail while disconnected")?;
    assert_eq!(err.kind(), std::io::ErrorKind::NotConnected);

    let connection = Connection::connect(&host, None, &cancel)?;
    let content = ops::read(&file)?;
    match result {
        Err(_) => assert_eq!(
            content, b"fn main() {}\n",
            "an interrupted save keeps the file"
        ),
        Ok(()) => assert_eq!(
            content.len(),
            128 * 1024 * 1024,
            "a finished save is complete"
        ),
    }
    if result.is_ok() {
        let listing = connection.run(&format!("ls -A '{dir}/src'"), None)?;
        let listing = String::from_utf8(listing.stdout)?;
        assert_eq!(
            listing.trim(),
            "main.rs",
            "a finished save leaves no temporary file"
        );
    }
    connection.run(&format!("rm -rf '{dir}'"), None)?;
    connection.close();
    let closed: Arc<Connection> = connection;
    assert!(matches!(
        closed.command("true"),
        Err(SshError::NotConnected { .. })
    ));
    Ok(())
}
