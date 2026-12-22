//! What a `cresoedit` command line asks for, and the hand-over to an instance that already runs.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::file_uri::{file_uri_path, percent_decode};

#[cfg(unix)]
pub mod instance;
#[cfg(windows)]
#[path = "launch/windows_instance.rs"]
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
    /// What lets the instance that opens the paths bring its window to the front.
    pub activation: LaunchActivation,
}

/// The tokens a launcher (file manager, app menu) gives the process it starts.
///
/// Only with them may
/// a window take focus from another application, so a launch that is handed over to the running
/// instance hands them over too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchActivation {
    /// `XDG_ACTIVATION_TOKEN` (Wayland).
    pub xdg_activation_token: Option<String>,
    /// `DESKTOP_STARTUP_ID` (X11 startup notification).
    pub desktop_startup_id: Option<String>,
}

impl LaunchActivation {
    /// The variable holding the Wayland activation token.
    pub const XDG_ACTIVATION_TOKEN: &str = crate::child_env::LAUNCH_TOKEN_VARS[0];
    /// The variable holding the X11 startup id.
    pub const DESKTOP_STARTUP_ID: &str = crate::child_env::LAUNCH_TOKEN_VARS[1];

    /// Reads the tokens with `var` (usually [`std::env::var_os`]). Empty and non-UTF-8 values,
    /// and values with a NUL byte, count as missing.
    #[must_use]
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let read = |name| {
            var(name)
                .and_then(|value| value.into_string().ok())
                .filter(|value| !value.is_empty() && !value.contains('\0'))
        };
        Self {
            xdg_activation_token: read(Self::XDG_ACTIVATION_TOKEN),
            desktop_startup_id: read(Self::DESKTOP_STARTUP_ID),
        }
    }

    /// Whether no token is known.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.xdg_activation_token.is_none() && self.desktop_startup_id.is_none()
    }
}

impl LaunchRequest {
    /// Reads the arguments after the program name.
    ///
    /// Every argument is a file or folder: an absolute path, a path relative to `cwd`, or a local
    /// `file://` URI. `.` and `..` are resolved by name, without following links. Arguments that
    /// start with `-` are options and are skipped (the binary reads them before the launch); after
    /// `--` everything is a path.
    #[must_use]
    pub fn from_args(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Self {
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut options_ended = false;
        for arg in args {
            let arg = if cfg!(windows) {
                with_final_backslash(arg)
            } else {
                arg
            };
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
        Self {
            paths,
            activation: LaunchActivation::default(),
        }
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
        Self {
            paths,
            activation: LaunchActivation::default(),
        }
    }
}

/// Undoes how Windows splits a command line at `"C:\dir\"`: the backslash before the closing quote
/// escapes it, so the argument arrives as `C:\dir"`. Explorer writes this for the root of a drive
/// and shells when they complete a folder name. No Windows path contains a quote.
fn with_final_backslash(arg: OsString) -> OsString {
    let fixed = arg
        .to_str()
        .and_then(|text| text.strip_suffix('"'))
        .map(|path| format!("{path}\\").into());
    fixed.unwrap_or(arg)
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
    for component in anchored(path, cwd).components() {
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

/// `cwd` joined with `path`. On Windows, `\dir` (the root of the current drive) and `C:dir` (a
/// folder on drive `C:`) are neither absolute nor relative to `cwd`: they take the drive of `cwd`,
/// or the root of the drive they name. Elsewhere such paths do not exist.
fn anchored(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    let cwd_prefix = cwd.components().next();
    let mut parts = path.components();
    match parts.next() {
        Some(Component::Prefix(prefix)) if cwd_prefix != Some(Component::Prefix(prefix)) => {
            PathBuf::from(prefix.as_os_str())
                .join(Component::RootDir)
                .join(parts.as_path())
        }
        Some(Component::Prefix(_)) => cwd.join(parts.as_path()),
        Some(Component::RootDir) => match cwd_prefix {
            Some(Component::Prefix(prefix)) => PathBuf::from(prefix.as_os_str()).join(path),
            _ => cwd.join(path),
        },
        _ => cwd.join(path),
    }
}

#[cfg(test)]
mod tests;
