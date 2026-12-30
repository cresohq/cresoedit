//! What setup registers for the user outside the install folder: the uninstall entry in Settings
//! ("Installed apps"), and on request the Explorer menu entries and the `bin` folder in `PATH`.
//!
//! Every change goes through a [`Changes`] record first, so a failed install restores the values
//! exactly as they were. Removal only touches entries that still point at this install folder.

use std::path::Path;

use crate::path_env::{add_entry, remove_entry};
use crate::registry::{Registry, Value};
use crate::{APP_EXE, APP_FOLDER, CLI_DIR, SetupError, UNINSTALLER};

#[cfg(test)]
mod tests;

/// The uninstall entry (Settings > Apps > Installed apps).
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\CresoEdit";
/// The user's environment; `Path` in it is the user part of `PATH`.
const ENVIRONMENT_KEY: &str = "Environment";
/// The value name of the user's `PATH`.
const PATH_NAME: &str = "Path";
/// The Explorer menu entries: folders, the empty space inside a folder, and files.
const EXPLORER_KEYS: [(&str, &str); 3] = [
    (r"Software\Classes\Directory\shell\CresoEdit", "%1"),
    (
        r"Software\Classes\Directory\Background\shell\CresoEdit",
        "%V",
    ),
    (r"Software\Classes\*\shell\CresoEdit", "%1"),
];

/// Which optional integrations to have after setup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Integrations {
    /// "Open with CresoEdit" in the Explorer menu of files and folders.
    pub explorer: bool,
    /// The `bin` folder with the console `cresoedit.exe` in the user's `PATH`.
    pub path: bool,
}

/// One value as it was before setup changed it.
#[derive(Debug, Clone)]
struct Previous {
    key: String,
    name: String,
    value: Option<Value>,
}

/// The values setup changed in this run, in order, so they can be put back.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    previous: Vec<Previous>,
    /// Keys this run created; a rollback deletes them again if they are empty then.
    created_keys: Vec<String>,
    environment_changed: bool,
}

impl Changes {
    /// Remembers `key` as created by this run when it does not exist yet.
    fn note_new_key(&mut self, registry: &dyn Registry, key: &str) -> Result<(), SetupError> {
        if !registry.key_exists(key)? {
            self.created_keys.push(key.to_owned());
        }
        Ok(())
    }

    /// Writes `value`, remembering what was there.
    fn set(
        &mut self,
        registry: &mut dyn Registry,
        key: &str,
        name: &str,
        value: &Value,
    ) -> Result<(), SetupError> {
        let before = registry.get(key, name)?;
        if before.as_ref() == Some(value) {
            return Ok(());
        }
        // Recorded once it happened: a rollback must not "undo" a write that failed.
        registry.set(key, name, value)?;
        self.previous.push(Previous {
            key: key.to_owned(),
            name: name.to_owned(),
            value: before,
        });
        Ok(())
    }

    /// Deletes a value, remembering what was there.
    fn delete(
        &mut self,
        registry: &mut dyn Registry,
        key: &str,
        name: &str,
    ) -> Result<(), SetupError> {
        let Some(before) = registry.get(key, name)? else {
            return Ok(());
        };
        registry.delete_value(key, name)?;
        self.previous.push(Previous {
            key: key.to_owned(),
            name: name.to_owned(),
            value: Some(before),
        });
        Ok(())
    }

    /// Puts every changed value back, newest first, and removes the keys this run created.
    /// Keeps going after a failure and returns the first one.
    pub(crate) fn restore(self, registry: &mut dyn Registry) -> Result<(), SetupError> {
        let mut first_error = None;
        for previous in self.previous.into_iter().rev() {
            let result = match &previous.value {
                Some(value) => registry.set(&previous.key, &previous.name, value),
                None => registry.delete_value(&previous.key, &previous.name),
            };
            if let Err(err) = result {
                first_error.get_or_insert(err);
            }
        }
        for key in self.created_keys.into_iter().rev() {
            if let Err(err) = registry.delete_empty_key(&key) {
                first_error.get_or_insert(err);
            }
        }
        if self.environment_changed {
            registry.announce_environment_change();
        }
        first_error.map_or(Ok(()), Err)
    }
}

/// A path as Windows shows it, without the `\\?\` prefix a canonical path may carry.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\")
        .map_or_else(|| text.clone(), str::to_owned)
}

/// `"C:\…\cresoedit.exe" "%1"`: the command an Explorer entry runs.
fn explorer_command(install_dir: &Path, argument: &str) -> String {
    format!("\"{}\" \"{argument}\"", shown(&install_dir.join(APP_EXE)))
}

/// Whether the entry under `key` was written for this install (its command starts our exe).
fn explorer_entry_is_ours(
    registry: &dyn Registry,
    install_dir: &Path,
    key: &str,
    argument: &str,
) -> Result<bool, SetupError> {
    let command = registry.get(&format!(r"{key}\command"), "")?;
    Ok(command
        .as_ref()
        .and_then(Value::text)
        .is_some_and(|text| text.eq_ignore_ascii_case(&explorer_command(install_dir, argument))))
}

/// Whether the uninstall entry belongs to the install in `install_dir`.
pub(crate) fn uninstall_entry_is_ours(
    registry: &dyn Registry,
    install_dir: &Path,
) -> Result<bool, SetupError> {
    let location = registry.get(UNINSTALL_KEY, "InstallLocation")?;
    Ok(location
        .as_ref()
        .and_then(Value::text)
        .is_some_and(|text| text.eq_ignore_ascii_case(&shown(install_dir))))
}

/// Writes the uninstall entry for `version`. An entry of another install folder is replaced:
/// Settings can only list one CresoEdit per user.
pub(crate) fn register_uninstall(
    registry: &mut dyn Registry,
    changes: &mut Changes,
    install_dir: &Path,
    version: &str,
) -> Result<(), SetupError> {
    changes.note_new_key(registry, UNINSTALL_KEY)?;
    let uninstaller = shown(&install_dir.join(UNINSTALLER));
    let values = [
        ("DisplayName", Value::Sz(APP_FOLDER.to_owned())),
        ("DisplayVersion", Value::Sz(version.to_owned())),
        ("Publisher", Value::Sz("CresoHQ".to_owned())),
        ("InstallLocation", Value::Sz(shown(install_dir))),
        ("DisplayIcon", Value::Sz(shown(&install_dir.join(APP_EXE)))),
        (
            "UninstallString",
            // Settings starts it in a console window: `--pause` keeps that open at the end.
            Value::Sz(format!("\"{uninstaller}\" uninstall --pause")),
        ),
        (
            "QuietUninstallString",
            Value::Sz(format!("\"{uninstaller}\" uninstall --quiet")),
        ),
        ("NoModify", Value::Dword(1)),
        ("NoRepair", Value::Dword(1)),
    ];
    for (name, value) in &values {
        changes.set(registry, UNINSTALL_KEY, name, value)?;
    }
    Ok(())
}

/// The value names of the uninstall entry, as [`register_uninstall`] writes them.
const UNINSTALL_VALUES: [&str; 9] = [
    "DisplayName",
    "DisplayVersion",
    "Publisher",
    "InstallLocation",
    "DisplayIcon",
    "UninstallString",
    "QuietUninstallString",
    "NoModify",
    "NoRepair",
];

/// Brings the Explorer entries and the `PATH` entry to `wanted`.
pub(crate) fn apply(
    registry: &mut dyn Registry,
    changes: &mut Changes,
    install_dir: &Path,
    wanted: Integrations,
) -> Result<(), SetupError> {
    if wanted.explorer {
        add_explorer(registry, changes, install_dir)?;
    } else {
        remove_explorer(registry, changes, install_dir)?;
    }
    set_path(registry, changes, &install_dir.join(CLI_DIR), wanted.path)
}

fn add_explorer(
    registry: &mut dyn Registry,
    changes: &mut Changes,
    install_dir: &Path,
) -> Result<(), SetupError> {
    for (key, argument) in EXPLORER_KEYS {
        // An entry of another CresoEdit folder is replaced; `changes` remembers it for a rollback.
        changes.note_new_key(registry, key)?;
        changes.note_new_key(registry, &format!(r"{key}\command"))?;
        changes.set(
            registry,
            key,
            "",
            &Value::Sz("Open with CresoEdit".to_owned()),
        )?;
        changes.set(
            registry,
            key,
            "Icon",
            &Value::Sz(shown(&install_dir.join(APP_EXE))),
        )?;
        changes.set(
            registry,
            &format!(r"{key}\command"),
            "",
            &Value::Sz(explorer_command(install_dir, argument)),
        )?;
    }
    Ok(())
}

fn remove_explorer(
    registry: &mut dyn Registry,
    changes: &mut Changes,
    install_dir: &Path,
) -> Result<(), SetupError> {
    for (key, argument) in EXPLORER_KEYS {
        if explorer_entry_is_ours(registry, install_dir, key, argument)? {
            let command = format!(r"{key}\command");
            changes.delete(registry, &command, "")?;
            changes.delete(registry, key, "Icon")?;
            changes.delete(registry, key, "")?;
            // Only keys that are empty now go; values someone else added keep theirs.
            registry.delete_empty_key(&command)?;
            registry.delete_empty_key(key)?;
        }
    }
    Ok(())
}

/// Adds `folder` to the user's `PATH`, or removes it, and leaves every other entry as it is.
/// Returns whether anything changed.
///
/// # Errors
///
/// Returns [`SetupError::Registry`] when the value cannot be read or written.
pub fn set_user_path(
    registry: &mut dyn Registry,
    folder: &Path,
    wanted: bool,
) -> Result<bool, SetupError> {
    let mut changes = Changes::default();
    set_path(registry, &mut changes, folder, wanted)?;
    Ok(changes.environment_changed)
}

fn set_path(
    registry: &mut dyn Registry,
    changes: &mut Changes,
    folder: &Path,
    wanted: bool,
) -> Result<(), SetupError> {
    let entry = shown(folder);
    let current = registry.get(ENVIRONMENT_KEY, PATH_NAME)?;
    let text = match &current {
        Some(Value::Sz(text) | Value::ExpandSz(text)) => text.as_str(),
        Some(Value::Dword(_)) => {
            return Err(SetupError::Registry(format!(
                r"HKCU\{ENVIRONMENT_KEY}\{PATH_NAME} is not text; setup leaves it alone"
            )));
        }
        None => "",
    };
    let updated = if wanted {
        add_entry(text, &entry)
    } else {
        remove_entry(text, &entry)
    };
    let Some(updated) = updated else {
        return Ok(());
    };
    // Keep the kind the user's value has; a new value expands like the system's own.
    let value = match current {
        Some(Value::Sz(_)) => Value::Sz(updated),
        _ => Value::ExpandSz(updated),
    };
    if !wanted && value.text() == Some("") {
        changes.delete(registry, ENVIRONMENT_KEY, PATH_NAME)?;
    } else {
        changes.set(registry, ENVIRONMENT_KEY, PATH_NAME, &value)?;
    }
    changes.environment_changed = true;
    registry.announce_environment_change();
    Ok(())
}

/// Removes the uninstall entry if it belongs to `install_dir`: its values, then the key if
/// nothing else is left in it. Uninstall does this last, once the files are gone.
pub(crate) fn remove_uninstall_entry(
    registry: &mut dyn Registry,
    install_dir: &Path,
) -> Result<(), SetupError> {
    if uninstall_entry_is_ours(registry, install_dir)? {
        for name in UNINSTALL_VALUES {
            registry.delete_value(UNINSTALL_KEY, name)?;
        }
        registry.delete_empty_key(UNINSTALL_KEY)?;
    }
    Ok(())
}

/// Removes everything setup registered for `install_dir`. Entries that point at another folder
/// stay.
#[cfg(test)]
pub(crate) fn remove_all(
    registry: &mut dyn Registry,
    changes: &mut Changes,
    install_dir: &Path,
) -> Result<(), SetupError> {
    apply(registry, changes, install_dir, Integrations::default())?;
    remove_uninstall_entry(registry, install_dir)
}
