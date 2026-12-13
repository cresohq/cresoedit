//! Creating, renaming, copying, and deleting files and folders on a host (Explorer actions).

use crate::error::SshError;
use crate::quote::sh_quote;
use crate::runner::Runner;

/// Exit code of the entry scripts when the destination already exists.
pub const EXIT_EXISTS: i32 = 17;

/// A change to the entries of a remote folder. Paths are absolute remote paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryOp<'a> {
    /// Create an empty file (and missing parent folders); fails when it exists.
    CreateFile(&'a str),
    /// Create one folder; fails when it exists.
    CreateDir(&'a str),
    /// Create a folder and its missing parents; succeeds when it exists.
    CreateDirAll(&'a str),
    /// Rename or move an entry, creating missing parent folders; fails when the destination
    /// exists.
    Rename {
        /// Source path.
        from: &'a str,
        /// Destination path.
        to: &'a str,
    },
    /// Copy an entry (folders recursively, symlinks as symlinks); fails when `to` exists.
    Copy {
        /// Source path.
        from: &'a str,
        /// Destination path.
        to: &'a str,
    },
    /// Delete a file, symlink, or folder with everything in it.
    Remove(&'a str),
}

/// Fails with [`EXIT_EXISTS`] when the quoted path exists (also as a dangling symlink).
fn refuse_existing(quoted: &str) -> String {
    format!(
        "if [ -e {quoted} ] || [ -L {quoted} ]; then echo {quoted}': File exists' >&2; exit {EXIT_EXISTS}; fi\n"
    )
}

fn script(op: &EntryOp<'_>) -> String {
    match op {
        EntryOp::CreateFile(path) => {
            let path = sh_quote(path);
            format!(
                "{}mkdir -p -- \"$(dirname -- {path})\" && : > {path}",
                refuse_existing(&path)
            )
        }
        EntryOp::CreateDir(path) => {
            let path = sh_quote(path);
            format!("{}mkdir -- {path}", refuse_existing(&path))
        }
        EntryOp::CreateDirAll(path) => format!("mkdir -p -- {}", sh_quote(path)),
        EntryOp::Rename { from, to } => {
            let (from, to) = (sh_quote(from), sh_quote(to));
            format!(
                "{}mkdir -p -- \"$(dirname -- {to})\" && mv -- {from} {to}",
                refuse_existing(&to)
            )
        }
        EntryOp::Copy { from, to } => {
            let (from, to) = (sh_quote(from), sh_quote(to));
            format!("{}cp -RP -- {from} {to}", refuse_existing(&to))
        }
        EntryOp::Remove(path) => format!("rm -rf -- {}", sh_quote(path)),
    }
}

/// Applies `op` on the host.
///
/// # Errors
///
/// Returns [`SshError::Remote`] with a "File exists" message when the destination exists
/// ([`is_exists_error`]), another [`SshError::Remote`] when the host refuses the change, or a
/// connection error.
pub fn apply(runner: &dyn Runner, op: &EntryOp<'_>) -> Result<(), SshError> {
    let output = runner.run(&script(op), None)?;
    if output.status == Some(EXIT_EXISTS) {
        return Err(SshError::Remote(output.stderr_summary()));
    }
    output.into_success().map(drop)
}

/// Whether `err` reports an existing destination.
pub fn is_exists_error(err: &SshError) -> bool {
    matches!(err, SshError::Remote(message) if message.ends_with("File exists"))
}

/// Whether an entry exists at the remote `path` (dangling symlinks included).
///
/// # Errors
///
/// Returns a connection error when the host is unreachable.
pub fn exists(runner: &dyn Runner, path: &str) -> Result<bool, SshError> {
    let quoted = sh_quote(path);
    let output = runner.run(&format!("[ -e {quoted} ] || [ -L {quoted} ]"), None)?;
    Ok(output.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::LocalShell;
    use std::error::Error;
    use std::fs;

    #[test]
    fn creates_renames_copies_and_removes() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().to_str().ok_or("utf-8")?;
        let file = format!("{base}/a/b/new file.txt");
        apply(&LocalShell, &EntryOp::CreateFile(&file))?;
        assert!(fs::metadata(&file)?.is_file());
        let again = apply(&LocalShell, &EntryOp::CreateFile(&file));
        assert!(again.as_ref().is_err_and(is_exists_error), "{again:?}");

        let folder = format!("{base}/a/c");
        apply(&LocalShell, &EntryOp::CreateDir(&folder))?;
        assert!(apply(&LocalShell, &EntryOp::CreateDir(&folder)).is_err());
        apply(
            &LocalShell,
            &EntryOp::CreateDirAll(&format!("{base}/x/y/z")),
        )?;
        apply(
            &LocalShell,
            &EntryOp::CreateDirAll(&format!("{base}/x/y/z")),
        )?;

        let moved = format!("{base}/a/c/moved.txt");
        apply(
            &LocalShell,
            &EntryOp::Rename {
                from: &file,
                to: &moved,
            },
        )?;
        assert!(!exists(&LocalShell, &file)?);
        assert!(exists(&LocalShell, &moved)?);

        let copy = format!("{base}/a/c copy");
        apply(
            &LocalShell,
            &EntryOp::Copy {
                from: &folder,
                to: &copy,
            },
        )?;
        assert!(fs::metadata(format!("{copy}/moved.txt"))?.is_file());
        let clash = apply(
            &LocalShell,
            &EntryOp::Copy {
                from: &folder,
                to: &copy,
            },
        );
        assert!(clash.as_ref().is_err_and(is_exists_error));

        apply(&LocalShell, &EntryOp::Remove(&format!("{base}/a")))?;
        assert!(!exists(&LocalShell, &format!("{base}/a"))?);
        Ok(())
    }
}
