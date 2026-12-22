//! Running Git for repositories on an SSH host.
//!
//! Every `git` command is first built as for a local repository (`git -C <root> …`). For a
//! remote root, [`prepare`] turns it into an `ssh` command that runs the same `git` on the
//! host: remote paths become host paths, and only Git's own environment variables travel
//! along. Without a live connection it fails instead of running Git locally.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::process::{Command, ExitStatus, Output, Stdio};

use creso_ssh::quote::sh_quote;
use creso_ssh::{RemotePath, Runner};

use crate::GitError;

/// A Git command ready to run. For a remote repository it is an `ssh` command and holds one of
/// the connection's short-command slots until dropped: keep it alive until the process ends.
pub(super) struct GitCommand {
    command: Command,
    permit: Option<creso_ssh::SessionPermit>,
}

impl GitCommand {
    /// Runs the command without input and collects its output.
    pub(super) fn output_without_input(&mut self) -> io::Result<Output> {
        let output = self.command.stdin(Stdio::null()).output()?;
        self.note_exit(output.status);
        Ok(output)
    }

    /// Tells the SSH connection how the command ended, for its connection status.
    pub(super) fn note_exit(&self, status: ExitStatus) {
        if let Some(permit) = &self.permit {
            permit.note_exit(status.code());
        }
    }
}

impl std::ops::Deref for GitCommand {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.command
    }
}

impl std::ops::DerefMut for GitCommand {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.command
    }
}

/// Environment variables forwarded to the host: Git's own settings and the locale.
fn is_forwarded(key: &str) -> bool {
    key.starts_with("GIT_") || key == "LC_ALL" || key == "LANG"
}

fn invalid(text: &OsStr) -> GitError {
    GitError::Io(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("argument is not valid UTF-8: {}", text.to_string_lossy()),
    ))
}

/// The host of the first remote path among the arguments, if any.
fn remote_host(command: &Command) -> Option<String> {
    command
        .get_args()
        .chain(command.get_current_dir().map(Path::as_os_str))
        .find_map(|arg| RemotePath::parse(Path::new(arg)).map(|remote| remote.host().to_owned()))
}

/// The script that runs `command` on `host`.
fn remote_script(command: &Command, host: &str) -> Result<String, GitError> {
    let mut script = String::new();
    for (key, value) in command.get_envs() {
        let key = key.to_str().ok_or_else(|| invalid(key))?;
        if !is_forwarded(key) {
            continue;
        }
        match value {
            Some(value) => {
                let value = value.to_str().ok_or_else(|| invalid(value))?;
                let _ = writeln!(script, "export {key}={}", sh_quote(value));
            }
            None => {
                let _ = writeln!(script, "unset {key}");
            }
        }
    }
    if let Some(dir) = command.get_current_dir() {
        let dir = host_path(dir.as_os_str(), host)?;
        let _ = writeln!(script, "cd -- {} || exit 1", sh_quote(&dir));
    }
    script.push_str("exec git");
    for arg in command.get_args() {
        script.push(' ');
        script.push_str(&sh_quote(&host_path(arg, host)?));
    }
    Ok(script)
}

/// An argument as the host sees it: remote paths on `host` become host paths.
fn host_path(arg: &OsStr, host: &str) -> Result<String, GitError> {
    let text = arg.to_str().ok_or_else(|| invalid(arg))?;
    match RemotePath::parse_str(text) {
        Some(remote) if remote.host() == host => Ok(remote.path().to_owned()),
        Some(remote) => Err(GitError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{remote} is on another host than {host}"),
        ))),
        None => Ok(text.to_owned()),
    }
}

/// Returns `command` unchanged for local repositories, or the `ssh` command that runs it on
/// the host of a remote repository. Standard streams must be set on the returned command.
///
/// # Errors
///
/// Returns [`GitError::Io`] with [`io::ErrorKind::NotConnected`] when the host is not
/// connected, or [`io::ErrorKind::InvalidInput`] for arguments that cannot be sent.
pub(super) fn prepare(command: Command) -> Result<GitCommand, GitError> {
    let Some(host) = remote_host(&command) else {
        return Ok(GitCommand {
            command,
            permit: None,
        });
    };
    let script = remote_script(&command, &host)?;
    let connection = creso_ssh::registry::get(&host).ok_or_else(|| {
        GitError::Io(io::Error::from(creso_ssh::SshError::NotConnected {
            host: host.clone(),
        }))
    })?;
    let permit = connection.session_permit();
    let command = connection
        .command(&script)
        .map_err(|err| GitError::Io(err.into()))?;
    Ok(GitCommand {
        command,
        permit: Some(permit),
    })
}

/// Reads a working-tree file, on the host for remote repositories.
pub(super) fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    if creso_ssh::is_remote(path) {
        creso_ssh::ops::read(path)
    } else {
        std::fs::read(path)
    }
}

/// Saves a working-tree file, on the host for remote repositories.
pub(super) fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if creso_ssh::is_remote(path) {
        if let Some(parent) = path.parent() {
            creso_ssh::ops::apply_entry_op(creso_ssh::ops::RemoteEntryOp::CreateDirAll(parent))?;
        }
        creso_ssh::ops::write(path, bytes)
    } else {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)
    }
}

/// Script that exits 0 when writing `full` stays inside `root` on the host: the target may not
/// be a symlink, no dangling symlink may lie on the way, and the deepest existing folder must
/// resolve (`pwd -P`) to a path under the resolved root.
fn inside_script(root: &str, full: &str) -> String {
    format!(
        "r=$(cd -P -- {root} 2>/dev/null && pwd -P) || exit 3\n\
         p={full}\n\
         [ -L \"$p\" ] && exit 3\n\
         while [ ! -e \"$p\" ]; do [ -L \"$p\" ] && exit 3; p=$(dirname -- \"$p\"); done\n\
         if [ -d \"$p\" ]; then d=$p; else d=$(dirname -- \"$p\"); fi\n\
         d=$(cd -P -- \"$d\" 2>/dev/null && pwd -P) || exit 3\n\
         case \"$d/\" in \"${{r%/}}\"/*) exit 0 ;; *) exit 3 ;; esac\n",
        root = sh_quote(root),
        full = sh_quote(full),
    )
}

/// Whether the remote `full` resolves inside the remote `root` on the host (symlinks resolved
/// there). `false` when the host is not connected or the paths name different hosts.
pub(super) fn resolves_inside(root: &Path, full: &Path) -> bool {
    let (Some(root_remote), Some(full_remote)) = (RemotePath::parse(root), RemotePath::parse(full))
    else {
        return false;
    };
    if root_remote.host() != full_remote.host() {
        return false;
    }
    let Some(connection) = creso_ssh::registry::get(root_remote.host()) else {
        return false;
    };
    connection
        .run(&inside_script(root_remote.path(), full_remote.path()), None)
        .is_ok_and(|output| output.success())
}

/// Whether a working-tree path exists, on the host for remote repositories.
pub(super) fn exists(path: &Path) -> bool {
    if creso_ssh::is_remote(path) {
        creso_ssh::ops::exists(path).unwrap_or(false)
    } else {
        path.exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote_git(args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(creso_ssh::encode("devbox", "/srv/my app"))
            .env("LC_ALL", "C")
            .env("PATH", "/local/only")
            .env_remove("GIT_LITERAL_PATHSPECS")
            .args(args);
        command
    }

    #[test]
    fn local_commands_are_unchanged() -> Result<(), GitError> {
        let mut command = Command::new("git");
        command.arg("-C").arg("/tmp/repo").arg("status");
        let prepared = prepare(command)?;
        assert_eq!(prepared.get_program(), "git");
        Ok(())
    }

    #[test]
    fn remote_commands_run_git_on_the_host() -> Result<(), GitError> {
        let command = remote_git(&["commit", "-m", "it's done"]);
        let script = remote_script(&command, "devbox")?;
        assert!(script.contains("export LC_ALL='C'"));
        assert!(script.contains("unset GIT_LITERAL_PATHSPECS"));
        assert!(!script.contains("/local/only"), "local PATH stays local");
        assert!(script.ends_with("exec git '-C' '/srv/my app' 'commit' '-m' 'it'\\''s done'"));
        Ok(())
    }

    #[test]
    fn remote_commands_without_a_connection_fail() {
        let err = prepare(remote_git(&["status"])).err();
        assert!(
            matches!(err, Some(GitError::Io(ref io)) if io.kind() == io::ErrorKind::NotConnected),
            "{err:?}"
        );
    }

    /// The check runs under a POSIX shell on the SSH host, with Unix symlinks.
    #[cfg(unix)]
    #[test]
    fn writes_may_not_follow_symlinks_out_of_the_root() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::symlink;
        let base = tempfile::tempdir()?;
        let base = base.path().canonicalize()?;
        let root = base.join("repo");
        let outside = base.join("outside");
        std::fs::create_dir_all(root.join("src"))?;
        std::fs::create_dir_all(&outside)?;
        std::fs::write(root.join("src/a.rs"), "a")?;
        symlink(outside.join("bashrc"), root.join("conf"))?;
        symlink(&outside, root.join("ldir"))?;
        symlink(root.join("src"), root.join("inner"))?;
        let allowed = |rel: &str| -> Result<bool, Box<dyn std::error::Error>> {
            let root_text = root.to_str().ok_or("utf-8")?;
            let full = root.join(rel);
            let script = inside_script(root_text, full.to_str().ok_or("utf-8")?);
            Ok(Command::new("/bin/sh")
                .arg("-c")
                .arg(script)
                .status()?
                .success())
        };
        assert!(allowed("src/a.rs")?);
        assert!(allowed("src/new/deep/file.rs")?);
        assert!(allowed("inner/b.rs")?, "symlinked folder inside the root");
        assert!(!allowed("conf")?, "dangling symlink to a file outside");
        assert!(!allowed("ldir/x")?, "symlinked folder outside");
        assert!(!allowed("../outside/x")?);
        assert!(!resolves_inside(
            &creso_ssh::encode("never-connected.invalid", "/srv"),
            &creso_ssh::encode("never-connected.invalid", "/srv/a")
        ));
        Ok(())
    }

    #[test]
    fn paths_on_other_hosts_are_refused() {
        let mut command = remote_git(&["worktree", "add"]);
        command.arg(creso_ssh::encode("other", "/x"));
        assert!(remote_script(&command, "devbox").is_err());
    }
}
