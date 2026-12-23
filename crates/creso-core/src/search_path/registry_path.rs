//! `PATH` as Windows gives it to programs started from now on.
//!
//! An installer changes the registry, not the `PATH` of programs that already run. `WinGet` adds
//! a package's own folder to the user's `PATH` when it may not create a link in its `Links`
//! folder (the usual case without administrator rights or Developer Mode), so a tool CresoEdit
//! just installed is only found through it.

use std::path::PathBuf;

use winsafe::{HKEY, RegistryValue, co};

/// Key of the environment variables of all users, below `HKEY_LOCAL_MACHINE`.
const SYSTEM_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
/// Key of the user's environment variables, below `HKEY_CURRENT_USER`.
const USER_KEY: &str = "Environment";

/// Existing folders of the system's and then the user's `PATH` in the registry, in their order.
pub(super) fn dirs() -> Vec<PathBuf> {
    [
        path_value(&HKEY::LOCAL_MACHINE, SYSTEM_KEY),
        path_value(&HKEY::CURRENT_USER, USER_KEY),
    ]
    .iter()
    .flatten()
    .flat_map(|path| std::env::split_paths(path).collect::<Vec<_>>())
    .filter(|dir| dir.is_absolute() && dir.is_dir())
    .collect()
}

/// The `Path` value of `key`, with the variables in it replaced.
fn path_value(root: &HKEY, key: &str) -> Option<String> {
    let flags = co::RRF::RT_REG_SZ | co::RRF::RT_REG_EXPAND_SZ | co::RRF::NOEXPAND;
    match root.RegGetValue(Some(key), Some("Path"), flags) {
        Ok(RegistryValue::Sz(path)) => Some(path),
        Ok(RegistryValue::ExpandSz(path)) => {
            Some(winsafe::ExpandEnvironmentStrings(&path).unwrap_or(path))
        }
        Ok(_) => None,
        Err(err) => {
            tracing::debug!(%err, key, "no PATH in the registry");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_path_lists_the_windows_folder_and_only_existing_ones() {
        let dirs = super::dirs();
        assert!(dirs.iter().any(|dir| dir.join("cmd.exe").is_file()));
        for dir in dirs {
            assert!(dir.is_absolute() && dir.is_dir(), "{}", dir.display());
        }
    }
}
