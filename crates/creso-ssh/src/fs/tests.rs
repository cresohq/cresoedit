use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use super::*;
use crate::runner::{LocalShell, RunOutput};

type TestResult = Result<(), Box<dyn Error>>;

fn utf8(path: &Path) -> Result<&str, Box<dyn Error>> {
    path.to_str().ok_or_else(|| "non-UTF-8 temp path".into())
}

/// A transport that loses the connection after sending `keep` bytes of a script's input.
struct DroppingShell {
    keep: usize,
}

impl Runner for DroppingShell {
    fn host(&self) -> &'static str {
        "flaky"
    }

    fn command(&self, script: &str) -> Result<Command, SshError> {
        LocalShell.command(script)
    }

    fn run(&self, script: &str, stdin: Option<&[u8]>) -> Result<RunOutput, SshError> {
        let mut child = self
            .command(script)?
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        if let (Some(mut pipe), Some(bytes)) = (child.stdin.take(), stdin) {
            let _ = pipe.write_all(bytes.get(..self.keep).unwrap_or(bytes));
            // The connection dies: the remote shell is gone before the input ends.
            child.kill()?;
        }
        child.wait()?;
        Err(SshError::Disconnected {
            host: self.host().to_owned(),
            detail: "Broken pipe".to_owned(),
        })
    }
}

/// A transport that delivers only the first `keep` bytes of the input and then closes it, as
/// a half-closed connection would.
struct TruncatingShell {
    keep: usize,
}

impl Runner for TruncatingShell {
    fn host(&self) -> &'static str {
        "truncating"
    }

    fn command(&self, script: &str) -> Result<Command, SshError> {
        LocalShell.command(script)
    }

    fn run(&self, script: &str, stdin: Option<&[u8]>) -> Result<RunOutput, SshError> {
        let cut = stdin.map(|bytes| bytes.get(..self.keep).unwrap_or(bytes));
        LocalShell.run(script, cut)
    }
}

#[test]
fn writes_and_reads_files() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("it's a file.txt");
    let path = utf8(&file)?;
    write_file(&LocalShell, path, b"first")?;
    assert_eq!(read_file(&LocalShell, path)?, b"first");
    write_file(&LocalShell, path, b"second version")?;
    assert_eq!(fs::read(&file)?, b"second version");
    write_file(&LocalShell, path, b"")?;
    assert_eq!(fs::read(&file)?, b"");
    let leftovers = fs::read_dir(dir.path())?.count();
    assert_eq!(leftovers, 1, "no temporary file stays behind");
    Ok(())
}

#[cfg(unix)]
#[test]
fn save_keeps_the_file_mode_and_writes_through_symlinks() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let script = dir.path().join("run.sh");
    fs::write(&script, "old")?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o750))?;
    write_file(&LocalShell, utf8(&script)?, b"new")?;
    assert_eq!(fs::metadata(&script)?.permissions().mode() & 0o777, 0o750);

    let link = dir.path().join("link.sh");
    std::os::unix::fs::symlink(&script, &link)?;
    write_file(&LocalShell, utf8(&link)?, b"through link")?;
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read(&script)?, b"through link");
    Ok(())
}

#[test]
fn a_dropped_connection_during_save_leaves_the_file_unchanged() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("main.rs");
    fs::write(&file, "fn main() {}\n")?;
    let big = vec![b'x'; 256 * 1024];
    let err = write_file(&DroppingShell { keep: 1024 }, utf8(&file)?, &big);
    assert!(
        matches!(err, Err(ref e) if e.is_connection_lost()),
        "{err:?}"
    );
    assert_eq!(fs::read_to_string(&file)?, "fn main() {}\n");
    Ok(())
}

#[test]
fn an_incomplete_upload_is_refused() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("notes.md");
    fs::write(&file, "keep me")?;
    let err = write_file(
        &TruncatingShell { keep: 3 },
        utf8(&file)?,
        b"replacement text",
    );
    let message = err.err().map_or_else(String::new, |e| e.to_string());
    assert!(message.contains("received 3 of 16 bytes"), "{message}");
    assert!(message.contains("left unchanged"), "{message}");
    assert_eq!(fs::read_to_string(&file)?, "keep me");
    assert_eq!(
        fs::read_dir(dir.path())?.count(),
        1,
        "temporary file removed"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_read_only_files() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("locked.txt");
    fs::write(&file, "locked")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444))?;
    let err = write_file(&LocalShell, utf8(&file)?, b"x");
    let io: std::io::Error = err.err().ok_or("save should fail")?.into();
    assert_eq!(io.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(fs::read_to_string(&file)?, "locked");
    Ok(())
}

#[test]
fn reading_a_missing_file_is_not_found() -> TestResult {
    let dir = tempfile::tempdir()?;
    let missing = dir.path().join("missing");
    let err = read_file(&LocalShell, utf8(&missing)?)
        .err()
        .ok_or("must fail")?;
    let io: std::io::Error = err.into();
    assert_eq!(io.kind(), std::io::ErrorKind::NotFound);
    Ok(())
}

#[cfg(unix)]
#[test]
fn lists_folders_with_hidden_and_odd_names() -> TestResult {
    let dir = tempfile::tempdir()?;
    fs::create_dir(dir.path().join("src"))?;
    fs::write(dir.path().join(".env"), "")?;
    fs::write(dir.path().join("a b'c.txt"), "")?;
    fs::write(dir.path().join("..odd"), "")?;
    std::os::unix::fs::symlink(dir.path().join("gone"), dir.path().join("dangling"))?;
    let mut entries = list_dir(&LocalShell, utf8(dir.path())?)?;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let summary: Vec<(&str, EntryKind)> =
        entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
    assert_eq!(
        summary,
        [
            ("..odd", EntryKind::File),
            (".env", EntryKind::File),
            ("a b'c.txt", EntryKind::File),
            ("dangling", EntryKind::BrokenLink),
            ("src", EntryKind::Dir),
        ]
    );
    assert!(list_dir(&LocalShell, "/definitely/missing/dir").is_err());
    Ok(())
}

#[test]
fn lists_project_files_up_to_a_limit() -> TestResult {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("src/nested"))?;
    fs::create_dir_all(dir.path().join("node_modules/pkg"))?;
    fs::write(dir.path().join("src/nested/lib.rs"), "")?;
    fs::write(dir.path().join("README.md"), "")?;
    fs::write(dir.path().join("node_modules/pkg/index.js"), "")?;
    let mut files = list_files(&LocalShell, utf8(dir.path())?, 100, false)?;
    files.sort();
    assert_eq!(files, ["README.md", "src/nested/lib.rs"]);
    let limited = list_files(&LocalShell, utf8(dir.path())?, 1, false)?;
    assert_eq!(limited.len(), 1);
    Ok(())
}

#[test]
fn resolves_folders_to_absolute_paths() -> TestResult {
    let dir = tempfile::tempdir()?;
    let real = dir.path().canonicalize()?;
    let resolved = resolve_dir(&LocalShell, utf8(dir.path())?)?;
    #[cfg(windows)]
    let resolved = {
        // Git Bash mounts the Windows temporary directory at /tmp.
        let output = LocalShell
            .run(&format!("cygpath -w {}", sh_quote(&resolved)), None)?
            .into_success()?;
        Path::new(String::from_utf8(output.stdout)?.trim()).canonicalize()?
    };
    assert_eq!(Path::new(&resolved), real);
    let home = resolve_dir(&LocalShell, "~")?;
    assert!(home.starts_with('/'));
    assert!(resolve_dir(&LocalShell, "/definitely/missing/dir").is_err());
    Ok(())
}

#[test]
fn parses_entry_records() {
    let entries = parse_entries(b"d/src\0f/a/b\0x/skip\0f/\0l/link\0");
    assert_eq!(
        entries,
        [
            RemoteEntry {
                name: "src".into(),
                kind: EntryKind::Dir
            },
            RemoteEntry {
                name: "a/b".into(),
                kind: EntryKind::File
            },
            RemoteEntry {
                name: "link".into(),
                kind: EntryKind::BrokenLink
            },
        ]
    );
}
