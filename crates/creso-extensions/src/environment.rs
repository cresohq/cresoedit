//! Environment variables a native extension receives.
//!
//! Extension processes start with a cleared environment. A package lists the variables it
//! needs in `environment = [...]` of its manifest, for example `HOME` for a tool that reads its
//! sign-in from the home folder. `PATH` is the editor's enriched search path, so tools installed
//! with Homebrew or in `~/.local/bin` are found also when the app was started from the desktop.
//!
//! On Windows every process also gets the few variables Windows itself expects (`SystemRoot`,
//! `SystemDrive`, `windir`, `TEMP`, `TMP`): without them temporary files would point at the
//! Windows folder and network or crypto calls can fail.
//!
//! This is no sandbox: a native extension runs as the user and can read files anyway. The list
//! keeps the default small and makes the need visible in the manifest.

use std::process::Command;
use std::sync::Arc;

/// Variables passed on Windows whatever the manifest lists: the system folders and the
/// temporary folder.
const WINDOWS_BASICS: [&str; 5] = ["SystemRoot", "SystemDrive", "windir", "TEMP", "TMP"];

/// Most variables one package can request.
pub const MAX_VARIABLES: usize = 16;
/// Longest variable name.
const MAX_NAME: usize = 64;

/// The variables passed to one package's processes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    names: Arc<[String]>,
}

impl Environment {
    /// Variables named in a validated manifest.
    pub fn new(names: &[String]) -> Self {
        Self {
            names: names.into(),
        }
    }

    /// The requested names.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Clears `command`'s environment, then sets each requested variable that is set for the
    /// editor. Blocking for `PATH` on its first use: call it off the UI thread.
    pub fn apply(&self, command: &mut Command) {
        command.env_clear();
        if cfg!(windows) {
            for name in WINDOWS_BASICS {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
        }
        for name in self.names.iter() {
            if name == "PATH" {
                creso_core::search_path::apply(command);
            } else if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
    }
}

/// Whether `name` is an uppercase variable name such as `HOME` or `XDG_CONFIG_HOME`.
pub fn valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME
        && name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_uppercase() || first == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `names` is a valid manifest list: few, valid and unique.
pub fn valid_list(names: &[String]) -> bool {
    names.len() <= MAX_VARIABLES
        && names.iter().all(|name| valid_name(name))
        && names
            .iter()
            .enumerate()
            .all(|(index, name)| !names.iter().take(index).any(|other| other == name))
}

#[cfg(test)]
mod tests {
    use super::{Environment, valid_list, valid_name};

    #[test]
    fn accepts_only_plain_uppercase_names() {
        for name in ["HOME", "PATH", "XDG_CONFIG_HOME", "_X1"] {
            assert!(valid_name(name), "{name}");
        }
        for name in ["", "home", "1X", "A-B", "A=B", "A B", &"A".repeat(65)] {
            assert!(!valid_name(name), "{name}");
        }
    }

    #[test]
    fn lists_are_short_and_unique() {
        let names = |list: &[&str]| {
            list.iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(valid_list(&names(&["HOME", "PATH"])));
        assert!(valid_list(&[]));
        assert!(!valid_list(&names(&["HOME", "HOME"])));
        assert!(!valid_list(&vec![String::from("A"); 17]));
    }

    #[test]
    fn passes_only_requested_variables() {
        let mut command = std::process::Command::new("true");
        Environment::new(&[String::from("PATH"), String::from("CRESO_UNSET_TEST_VAR")])
            .apply(&mut command);
        let names: Vec<_> = command
            .get_envs()
            .filter(|(_, value)| value.is_some())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .filter(|name| !is_windows_basic(name))
            .collect();
        assert_eq!(names, ["PATH"]);
    }

    /// Whether `name` is one of the variables Windows processes always get.
    fn is_windows_basic(name: &str) -> bool {
        cfg!(windows)
            && super::WINDOWS_BASICS
                .iter()
                .any(|basic| basic.eq_ignore_ascii_case(name))
    }

    #[cfg(windows)]
    #[test]
    fn windows_processes_keep_the_system_and_temporary_folders() {
        let mut command = std::process::Command::new("cmd");
        Environment::new(&[]).apply(&mut command);
        let passed = |wanted: &str| {
            command
                .get_envs()
                .any(|(name, value)| value.is_some() && name.eq_ignore_ascii_case(wanted))
        };
        for name in ["SystemRoot", "TEMP"] {
            assert_eq!(passed(name), std::env::var_os(name).is_some(), "{name}");
        }
        assert!(!passed("USERPROFILE"));
    }
}
