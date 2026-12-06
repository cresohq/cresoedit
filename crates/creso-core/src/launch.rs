//! What a `cresoedit` command line asks for, and the hand-over to an instance that already runs.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::file_uri::file_uri_path;

#[cfg(unix)]
pub mod instance;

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
