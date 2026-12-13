//! File operations on a host, written as small POSIX `sh` scripts so they work on any Linux
//! host (and macOS) without installing anything.

use std::io::Read;
use std::process::Stdio;

use crate::error::SshError;
use crate::quote::sh_quote;
use crate::runner::Runner;

pub mod entries;

/// Marker in the names of the temporary files a save writes next to its target.
///
/// File watchers ignore names that contain it.
pub const SAVE_TEMP_MARKER: &str = ".creso-tmp-";

/// Exit code of the save script when it received fewer bytes than announced.
const EXIT_INCOMPLETE: i32 = 75;

/// Reads the whole file at the absolute remote `path`.
///
/// # Errors
///
/// Returns [`SshError::Remote`] when the file cannot be read (missing, a folder, no
/// permission), or a connection error.
pub fn read_file(runner: &dyn Runner, path: &str) -> Result<Vec<u8>, SshError> {
    let script = format!("exec cat -- {}", sh_quote(path));
    Ok(runner.run(&script, None)?.into_success()?.stdout)
}

/// Script that saves standard input to `path`: written to a temporary file next to it, checked
/// for the announced length, and renamed over the target only when complete.
fn write_script(path: &str, len: usize) -> String {
    format!(
        r#"p={path}; n={len}
d=$(dirname -- "$p"); b=$(basename -- "$p")
t="$d/.$b{marker}$$"
trap 'rm -f -- "$t"' EXIT HUP INT TERM
if [ -e "$p" ] && [ ! -w "$p" ]; then echo "$p: Permission denied" >&2; exit 13; fi
if [ -f "$p" ]; then cp -p -- "$p" "$t" 2>/dev/null || :; fi
cat > "$t" || exit 1
got=$(wc -c < "$t" | tr -d ' ')
if [ "$got" != "$n" ]; then echo "upload incomplete: received $got of $n bytes" >&2; exit {incomplete}; fi
if [ -L "$p" ]; then cat -- "$t" > "$p" || exit 1; else mv -f -- "$t" "$p" || exit 1; fi
"#,
        path = sh_quote(path),
        marker = SAVE_TEMP_MARKER,
        incomplete = EXIT_INCOMPLETE,
    )
}

/// Saves `bytes` to the absolute remote `path`.
///
/// The target is only replaced once the host received every byte, so a connection that drops
/// during the save leaves the previous file untouched. Symlinked targets are written through.
///
/// # Errors
///
/// Returns a connection error when the host is unreachable or the connection drops,
/// [`SshError::Remote`] when the upload arrived incomplete or the host refused the write.
pub fn write_file(runner: &dyn Runner, path: &str, bytes: &[u8]) -> Result<(), SshError> {
    let output = runner.run(&write_script(path, bytes.len()), Some(bytes))?;
    if output.status == Some(EXIT_INCOMPLETE) {
        return Err(SshError::Remote(format!(
            "{}; the file on the host was left unchanged",
            output.stderr_summary()
        )));
    }
    output.into_success().map(drop)
}

/// Resolves `path` on the host to an absolute, symlink-free folder path.
///
/// `~` and `~/…` start at the remote user's home folder; an empty path means the home folder.
///
/// # Errors
///
/// Returns [`SshError::Remote`] when the folder does not exist or is not accessible.
pub fn resolve_dir(runner: &dyn Runner, path: &str) -> Result<String, SshError> {
    let path = path.trim();
    let target = if path.is_empty() || path == "~" {
        "\"$HOME\"".to_owned()
    } else if let Some(rest) = path.strip_prefix("~/") {
        format!("\"$HOME\"/{}", sh_quote(rest))
    } else {
        sh_quote(path)
    };
    let script = format!("cd -- {target} && pwd -P");
    let output = runner.run(&script, None)?.into_success()?;
    let resolved = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if resolved.starts_with('/') {
        Ok(resolved)
    } else {
        Err(SshError::Protocol(format!(
            "not an absolute path: {resolved}"
        )))
    }
}

/// Kind of a folder entry on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file (or anything that is not a folder).
    File,
    /// A folder, or a symlink to one.
    Dir,
    /// A symlink whose target is missing.
    BrokenLink,
}

/// One entry of a remote folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    /// File name without the folder.
    pub name: String,
    /// What the entry is.
    pub kind: EntryKind,
}

/// Lists the entries of the remote folder `dir` (hidden ones included), unsorted.
///
/// # Errors
///
/// Returns [`SshError::Remote`] when the folder cannot be read.
pub fn list_dir(runner: &dyn Runner, dir: &str) -> Result<Vec<RemoteEntry>, SshError> {
    let script = format!(
        r#"cd -- {dir} || exit 1
for f in * .[!.]* ..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  if [ -d "$f" ]; then k=d; elif [ -e "$f" ]; then k=f; else k=l; fi
  printf '%s/%s\0' "$k" "$f"
done"#,
        dir = sh_quote(dir)
    );
    let output = runner.run(&script, None)?.into_success()?;
    Ok(parse_entries(&output.stdout))
}

/// Parses the `kind/name\0` records of [`list_dir`].
fn parse_entries(stdout: &[u8]) -> Vec<RemoteEntry> {
    stdout
        .split(|byte| *byte == 0)
        .filter_map(|record| {
            let text = String::from_utf8_lossy(record);
            let (kind, name) = text.split_once('/')?;
            let kind = match kind {
                "d" => EntryKind::Dir,
                "f" => EntryKind::File,
                "l" => EntryKind::BrokenLink,
                _ => return None,
            };
            (!name.is_empty()).then(|| RemoteEntry {
                name: name.to_owned(),
                kind,
            })
        })
        .collect()
}

/// Heavy build and dependency folders that listings and searches always skip, matching
/// `creso_projects::is_always_skipped_dir_name`. `.git` is skipped as well.
pub const SKIPPED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".turbo",
    "Pods",
    ".gradle",
];

/// Script that prints every file below the current folder as `relative/path\0`.
fn list_files_script(root: &str, respect_gitignore: bool) -> String {
    let prune = SKIPPED_DIRS
        .iter()
        .map(|name| format!("-name {}", sh_quote(name)))
        .collect::<Vec<_>>()
        .join(" -o ");
    let find = format!(
        "find . \\( {prune} \\) -prune -o -type f -print | sed 's|^\\./||' | tr '\\n' '\\000'"
    );
    if respect_gitignore {
        format!(
            "cd -- {root} || exit 1\nif command -v git >/dev/null 2>&1 && git rev-parse --is-inside-work-tree >/dev/null 2>&1; then git ls-files -z --cached --others --exclude-standard | {filter}; else {find}; fi",
            filter = skip_filter(),
            root = sh_quote(root)
        )
    } else {
        format!("cd -- {root} || exit 1\n{find}", root = sh_quote(root))
    }
}

/// A `grep` filter that drops NUL-separated paths inside [`SKIPPED_DIRS`] (Git lists them when
/// they are not ignored).
fn skip_filter() -> String {
    let names = SKIPPED_DIRS
        .iter()
        .map(|name| name.replace('.', "\\."))
        .collect::<Vec<_>>()
        .join("|");
    format!("tr '\\000' '\\n' | grep -Ev '(^|/)({names})/' | tr '\\n' '\\000'")
}

/// Lists up to `max` files below the remote folder `root` as paths relative to it.
///
/// With `respect_gitignore` and Git installed on the host, ignored files are left out.
///
/// # Errors
///
/// Returns [`SshError::Remote`] when the folder cannot be read, or a connection error.
pub fn list_files(
    runner: &dyn Runner,
    root: &str,
    max: usize,
    respect_gitignore: bool,
) -> Result<Vec<String>, SshError> {
    let mut command = runner.command(&list_files_script(root, respect_gitignore))?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn()?;
    let mut files = Vec::new();
    let mut pending = Vec::new();
    let mut buffer = [0_u8; 16 * 1024];
    if let Some(mut stdout) = child.stdout.take() {
        'read: loop {
            let read = stdout.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            pending.extend_from_slice(buffer.get(..read).unwrap_or_default());
            while let Some(end) = pending.iter().position(|byte| *byte == 0) {
                let record: Vec<u8> = pending.drain(..=end).collect();
                let name = String::from_utf8_lossy(record.get(..end).unwrap_or_default());
                if !name.is_empty() {
                    files.push(name.into_owned());
                }
                if files.len() >= max {
                    break 'read;
                }
            }
        }
    }
    // Stops a listing cut short at `max`; harmless when it already exited.
    let _ = child.kill();
    let status = child.wait()?;
    if files.is_empty()
        && let Some(code) = status.code()
        && code != 0
    {
        let output = crate::runner::RunOutput {
            status: Some(code),
            ..Default::default()
        };
        if let Some(err) = runner.transport_error(&output) {
            return Err(err);
        }
        return Err(SshError::Remote(format!("could not list {root}")));
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
