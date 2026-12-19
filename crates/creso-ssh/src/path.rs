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
pub fn display(path: &Path) -> String {
    RemotePath::parse(path).map_or_else(|| path.display().to_string(), |remote| remote.to_string())
}

/// The host of a remote `path`, or `None` for local paths.
pub fn host_of(path: &Path) -> Option<&str> {
    RemotePath::parse(path).map(|remote| remote.host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn parses_and_encodes_remote_paths() {
        let path = encode("devbox", "/home/me/app/");
        assert_eq!(path, PathBuf::from("ssh://devbox/home/me/app"));
        let remote = RemotePath::parse(&path);
        assert_eq!(remote.as_ref().map(RemotePath::host), Some("devbox"));
        assert_eq!(remote.as_ref().map(RemotePath::path), Some("/home/me/app"));
        assert_eq!(display(&path), "devbox:/home/me/app");
        assert_eq!(encode("h", "/"), PathBuf::from("ssh://h/"));
        assert_eq!(
            RemotePath::parse(Path::new("ssh://h"))
                .as_ref()
                .map(RemotePath::path),
            Some("/")
        );
        assert_eq!(encode("h", "rel"), PathBuf::from("ssh://h/rel"));
    }

    #[test]
    fn local_paths_are_not_remote() {
        for local in [
            "/home/me",
            "ssh:host",
            "ssh",
            "./ssh:/h",
            "ssh://-oProxy/x",
            "ssh:// h/x",
        ] {
            assert!(!is_remote(Path::new(local)), "{local}");
        }
        assert_eq!(display(Path::new("/tmp/a")), "/tmp/a");
    }

    #[test]
    fn path_operations_keep_the_remote_form() {
        let root = encode("me@example.com", "/srv/app");
        let file = root.join("src").join("main.rs");
        assert!(file.starts_with(&root));
        assert_eq!(
            file.strip_prefix(&root).ok(),
            Some(Path::new("src/main.rs"))
        );
        assert_eq!(
            RemotePath::parse(&file).as_ref().map(RemotePath::path),
            Some("/srv/app/src/main.rs")
        );
        let parent = file.parent().map(Path::to_path_buf);
        assert_eq!(parent, Some(encode("me@example.com", "/srv/app/src")));
        // Component-wise normalization collapses `//`; the single-slash form still parses.
        let normalized: PathBuf = file.components().collect();
        assert_eq!(
            RemotePath::parse(&normalized)
                .as_ref()
                .map(|r| (r.host(), r.path())),
            Some(("me@example.com", "/srv/app/src/main.rs"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_join_cannot_turn_a_remote_root_into_a_local_path() {
        let path = Path::new(r"ssh:\devbox\src").join("main.rs");
        assert!(is_remote(&path));
        assert_eq!(display(&path), "devbox:/src/main.rs");
        assert!(!is_remote(Path::new(r"C:\src\main.rs")));
    }

    proptest! {
        #[test]
        fn encode_parse_round_trip(
            host in "[a-zA-Z0-9_.@:-]{1,20}".prop_filter("no leading dash", |h| !h.starts_with('-')),
            segments in proptest::collection::vec("[a-zA-Z0-9 ._-]{1,12}", 0..6),
        ) {
            let remote = format!("/{}", segments.join("/"));
            let path = encode(&host, &remote);
            let parsed = RemotePath::parse(&path);
            prop_assert_eq!(parsed.as_ref().map(RemotePath::host), Some(host.as_str()));
            let expected = if remote.len() > 1 { remote.trim_end_matches('/') } else { "/" };
            prop_assert_eq!(parsed.as_ref().map(RemotePath::path), Some(expected));
        }
    }
}
