//! The command line of `cresoedit`: help, version, and the paths to open.
//!
//! [`parse`] decides from the arguments alone what the process does, before any config,
//! logging, or window starts. Paths themselves are read later by the launch code
//! (`creso_core::LaunchRequest::from_args`); here they only need to be told apart from options.

use std::ffi::OsString;
use std::fmt;

use creso_core::launch::CHAT_ARG_PREFIX;

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Start the editor (and open any paths given).
    Run,
    /// Print the usage and exit.
    Help,
    /// Print the version and exit.
    Version,
    /// An option this binary does not know.
    Unknown(String),
}

/// The text `--version` prints.
pub(crate) fn version_text() -> String {
    format!("cresoedit {}\n", env!("CARGO_PKG_VERSION"))
}

/// The text `--help` prints.
pub(crate) fn help_text() -> String {
    format!(
        "CresoEdit {version}

Usage: cresoedit [OPTIONS] [PATH]...

Starts CresoEdit and opens the given files and folders. When CresoEdit is already
running, they open in its window.

Arguments:
  [PATH]...      Files or folders to open: paths or file:// URIs

Options:
  -h, --help     Print this help and exit
  -V, --version  Print the version and exit
  --             Read every following argument as a path, even if it starts with '-'
",
        version = env!("CARGO_PKG_VERSION")
    )
}

/// The message for an unknown option, with the hint to `--help`.
pub(crate) fn unknown_option_text(option: &str) -> String {
    format!(
        "cresoedit: unknown option '{}'\nTry 'cresoedit --help' for more information.\n",
        Escaped(option)
    )
}

/// Reads the arguments after the program name.
///
/// The first help or version option wins; an unknown option before it is an error. After `--`
/// every argument is a path. Arguments that macOS adds on its own (`-psn_…` from older
/// Finder launches, and `-NS…`/`-Apple…` user default overrides with their value) are skipped.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Command {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        // Not valid UTF-8: never one of our options, so it is a path.
        let Some(text) = arg.to_str() else {
            continue;
        };
        match text {
            "--" => break,
            "-h" | "--help" => return Command::Help,
            "-V" | "--version" => return Command::Version,
            _ if text.starts_with("-psn_") => {}
            // From the notification of an agent that asks.
            _ if text.starts_with(CHAT_ARG_PREFIX) => {}
            _ if is_macos_default(text) => {
                args.next();
            }
            _ if text.starts_with('-') => return Command::Unknown(text.to_owned()),
            _ => {}
        }
    }
    Command::Run
}

/// Whether `text` names a macOS user default (`-NSDocumentRevisionsDebugMode YES`,
/// `-AppleLanguages (de)`), which macOS reads from the arguments by itself.
fn is_macos_default(text: &str) -> bool {
    let Some(key) = text.strip_prefix('-') else {
        return false;
    };
    ["NS", "Apple"]
        .iter()
        .any(|prefix| key.len() > prefix.len() && key.starts_with(prefix))
}

/// Shows control characters of an argument escaped, so it cannot move the terminal's cursor.
struct Escaped<'a>(&'a str);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for ch in self.0.chars() {
            if ch.is_control() {
                write!(f, "{}", ch.escape_default())?;
            } else {
                write!(f, "{ch}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
