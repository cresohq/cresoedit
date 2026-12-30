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

/// Whether `path` exists on the host and is in the folder `root` once every link is followed.
///
/// # Errors
///
/// Returns [`SshError::Remote`] when `root` cannot be opened, or a connection error.
pub fn is_inside(runner: &dyn Runner, root: &str, path: &str) -> Result<bool, SshError> {
    let (root, path) = (sh_quote(root), sh_quote(path));
    let script = format!(
        "root=$(cd -- {root} && pwd -P) || exit 1
if [ -d {path} ]; then at=$(cd -- {path} && pwd -P)
elif [ -L {path} ]; then at=$(readlink -f -- {path})
elif [ -e {path} ]; then at=$(cd -- \"$(dirname -- {path})\" && pwd -P)/file
else exit 0; fi
root=${{root%/}}
case \"$at\" in \"$root/\"*) echo inside;; esac"
    );
    let output = runner.run(&script, None)?.into_success()?;
    Ok(output.stdout.trim_ascii() == b"inside")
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

    /// Links and the paths of a Unix host.
    #[cfg(unix)]
    #[test]
    fn links_out_of_a_folder_are_not_inside() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().to_str().ok_or("utf-8")?;
        fs::create_dir_all(dir.path().join("app/it's src"))?;
        fs::create_dir(dir.path().join("app-old"))?;
        for file in ["app/it's src/main.rs", "app-old/key", "key"] {
            fs::write(dir.path().join(file), "text")?;
        }
        for (target, link) in [
            ("key", "app/key"),
            ("app/it's src/main.rs", "app/main.rs"),
            ("app-old", "app/old"),
        ] {
            std::os::unix::fs::symlink(dir.path().join(target), dir.path().join(link))?;
        }
        for (path, inside) in [
            ("it's src", true),
            ("it's src/main.rs", true),
            ("main.rs", true),
            ("key", false),
            ("old", false),
            ("old/key", false),
            ("gone.rs", false),
            ("../key", false),
            ("../app-old/key", false),
        ] {
            let found = is_inside(
                &LocalShell,
                &format!("{base}/app"),
                &format!("{base}/app/{path}"),
            )?;
            assert_eq!(found, inside, "{path}");
        }
        assert!(is_inside(&LocalShell, "/", "/bin/sh")?);
        assert!(is_inside(&LocalShell, &format!("{base}/none"), base).is_err());
        Ok(())
    }
}
