//! What a `cresoedit` command line asks for, and the hand-over to an instance that already runs.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::file_uri::{file_uri_path, percent_decode};

#[cfg(unix)]
pub mod instance;
#[cfg(unix)]
pub mod shell_command;

/// The bundle identifier of the macOS app. The `cresoedit` command finds the app by it.
pub const MACOS_BUNDLE_ID: &str = "dev.cresoedit.app";

/// Start of the URL the `cresoedit` command on macOS hands to the app, followed by
/// `cwd=<dir>` and one `arg=<argument>` per argument, every byte percent-encoded.
pub const COMMAND_URL_PREFIX: &str = "cresoedit://open?";

/// The files and folders a launch asks to open. Empty for a plain start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    /// Absolute paths, in the order given, without duplicates.
    pub paths: Vec<PathBuf>,
}

impl LaunchRequest {
    /// Reads the arguments after the program name.
    ///
    /// Every argument is a file or folder: an absolute path, a path relative to `cwd`, or a local
    /// `file://` URI. `.` and `..` are resolved by name, without following links. Arguments that
    /// start with `-` are options and are skipped (none exist yet); after `--` everything is a
    /// path.
    #[must_use]
    pub fn from_args(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Self {
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut options_ended = false;
        for arg in args {
            if arg.is_empty() {
                continue;
            }
            let text = arg.to_str();
            if !options_ended && text == Some("--") {
                options_ended = true;
                continue;
            }
            if !options_ended && text.is_some_and(|text| text.starts_with('-')) {
                continue;
            }
            let Some(path) = text
                .filter(|text| text.starts_with("file://"))
                .map_or_else(|| Some(PathBuf::from(&arg)), file_uri_path)
                .map(|path| absolute(&path, cwd))
            else {
                continue;
            };
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        Self { paths }
    }

    /// Reads the URLs macOS hands to the app: `file://` URLs from Finder, the Dock, and `open`,
    /// and the URL of the `cresoedit` command ([`COMMAND_URL_PREFIX`]), whose arguments are read
    /// like [`Self::from_args`]. Other URLs are skipped.
    #[must_use]
    pub fn from_urls(urls: &[impl AsRef<str>]) -> Self {
        let mut paths: Vec<PathBuf> = Vec::new();
        for url in urls {
            let url = url.as_ref();
            let found = url
                .strip_prefix(COMMAND_URL_PREFIX)
                .map_or_else(|| file_uri_path(url).into_iter().collect(), command_paths);
            for path in found {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        Self { paths }
    }
}

/// The paths of a `cresoedit` command URL. Empty without an absolute `cwd`.
fn command_paths(query: &str) -> Vec<PathBuf> {
    let mut cwd = None;
    let mut args = Vec::new();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let Some(value) = percent_decode(value) else {
            continue;
        };
        match key {
            "cwd" => cwd = Some(PathBuf::from(value)),
            "arg" => args.push(OsString::from(value)),
            _ => {}
        }
    }
    cwd.filter(|cwd| cwd.is_absolute())
        .map_or_else(Vec::new, |cwd| LaunchRequest::from_args(args, &cwd).paths)
}

/// `path` as an absolute path below `cwd`, with `.` and `..` resolved by name.
fn absolute(path: &Path, cwd: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in cwd.join(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    resolved
}

#[cfg(test)]
mod tests;
