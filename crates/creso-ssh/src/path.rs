//! Remote paths: how a file on an SSH host is named inside CresoEdit.
//!
//! The rest of the editor identifies files by [`PathBuf`]. A remote file is stored as
//! `ssh://<host>/<absolute remote path>`, for example `ssh://devbox/home/me/app/src/main.rs`.
//! That form never names a local file (it is not an absolute local path), shows the host in
//! tabs and titles, and keeps working with `join`, `parent`, `starts_with`, and
//! `strip_prefix`. [`RemotePath::parse`] also accepts the single-slash form (`ssh:/devbox/…`)
//! that component-wise path normalization produces.

use std::fmt;
use std::path::{Path, PathBuf};

/// Scheme prefix of every remote path.
pub const SCHEME: &str = "ssh:";

/// A file or folder on an SSH host, borrowed from a path in the remote form.
#[cfg_attr(unix, derive(Copy))]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemotePath<'a> {
    host: &'a str,
    path: &'a str,
    #[cfg(windows)]
    normalized: Option<String>,
}

impl<'a> RemotePath<'a> {
    /// Splits a path in the remote form into host and remote path, or `None` for local paths.
    pub fn parse(path: &'a Path) -> Option<Self> {
        Self::parse_str(path.to_str()?)
    }

    /// Like [`Self::parse`], for a string.
    pub fn parse_str(text: &'a str) -> Option<Self> {
        let rest = text.strip_prefix(SCHEME)?;
        let separator = |c| c == '/' || (cfg!(windows) && c == '\\');
        let rest = rest.trim_start_matches(separator);
        if rest.len() + SCHEME.len() == text.len() {
            // `ssh:host` without a slash is a relative local name, not a remote path.
            return None;
        }
        let (host, path) = rest
            .find(separator)
            .map_or((rest, "/"), |slash| rest.split_at(slash));
        if !is_valid_host(host) {
            return None;
        }
        Some(Self {
            host,
            path,
            #[cfg(windows)]
            normalized: path.contains('\\').then(|| path.replace('\\', "/")),
        })
    }

    /// The SSH destination (`devbox`, `me@example.com`, an alias from `~/.ssh/config`).
    pub const fn host(&self) -> &'a str {
        self.host
    }

    /// The absolute path on the host, always starting with `/`.
    #[cfg(unix)]
    pub const fn path(&self) -> &'a str {
        self.path
    }

    /// The absolute POSIX path, including any components joined on Windows.
    #[cfg(windows)]
    pub fn path(&self) -> &str {
        self.normalized.as_deref().unwrap_or(self.path)
    }

    /// The borrowed host-relative part with the client's original separators.
    pub const fn client_path(&self) -> &'a str {
        self.path
    }
}

impl fmt::Display for RemotePath<'_> {
    /// Shows the remote file as `host:/path`, the form `scp` and `ssh` users know.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host, self.path())
    }
}

/// Whether `host` can be used as an SSH destination in a remote path.
///
/// Rejects empty names, whitespace, control characters, slashes, and a leading `-` (which
/// `ssh` would read as an option).
pub fn is_valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| !c.is_whitespace() && !c.is_control() && c != '/' && c != '\\')
}

/// Whether `path` names a file on an SSH host.
pub fn is_remote(path: &Path) -> bool {
    RemotePath::parse(path).is_some()
}

/// Builds the remote form of `remote_path` on `host`.
///
/// `remote_path` should be absolute; a relative one is anchored at `/`. Trailing slashes are
/// dropped except for the root itself.
pub fn encode(host: &str, remote_path: &str) -> PathBuf {
    let trimmed = remote_path.trim_end_matches('/');
    let mut text = String::with_capacity(SCHEME.len() + 2 + host.len() + trimmed.len() + 1);
    text.push_str(SCHEME);
    text.push_str("//");
    text.push_str(host);
    if !trimmed.starts_with('/') {
        text.push('/');
    }
    text.push_str(trimmed);
    PathBuf::from(text)
}

/// Shows `path` for people: `host:/remote/path` for remote paths, the plain path otherwise.
///
/// On Windows, local paths drop the verbatim prefix that canonical paths carry
/// (`\\?\C:\src` shows as `C:\src`, `\\?\UNC\server\share` as `\\server\share`).
pub fn display(path: &Path) -> String {
    RemotePath::parse(path).map_or_else(|| plain(path), |remote| remote.to_string())
}

/// `path` as text, without the Windows verbatim prefix (`\\?\C:\src` as `C:\src`).
/// Remote paths keep their `ssh://` form; on other systems this is `path.display()`.
pub fn plain(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        without_verbatim_prefix(&text).into_owned()
    } else {
        text
    }
}

/// `text` without a leading Windows verbatim prefix (`\\?\` before a drive, `\\?\UNC\`).
/// Other verbatim forms (`\\?\Volume{…}`) have no plain spelling and stay unchanged.
fn without_verbatim_prefix(text: &str) -> std::borrow::Cow<'_, str> {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}").into();
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if is_drive_path(rest) => rest.into(),
        _ => text.into(),
    }
}

/// Whether `text` starts with a drive letter, a colon, and a backslash or its end.
fn is_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    matches!(bytes, [letter, b':', ..] if letter.is_ascii_alphabetic())
        && matches!(bytes.get(2), None | Some(b'\\'))
}

/// The host of a remote `path`, or `None` for local paths.
pub fn host_of(path: &Path) -> Option<&str> {
    RemotePath::parse(path).map(|remote| remote.host)
}

/// The remote form of `link`, a path as programs on the host of `dir` print it: absolute on that
/// host, or relative to `dir`. `None` when `dir` is local.
pub fn linked(dir: &Path, link: &Path) -> Option<PathBuf> {
    let base = RemotePath::parse(dir)?;
    if is_remote(link) {
        return Some(link.to_path_buf());
    }
    let link = link.to_str()?;
    let absolute = if link.starts_with('/') {
        link.to_owned()
    } else {
        format!("{}/{link}", base.path().trim_end_matches('/'))
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in absolute.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    Some(encode(base.host(), &format!("/{}", parts.join("/"))))
}

#[cfg(test)]
mod tests;
