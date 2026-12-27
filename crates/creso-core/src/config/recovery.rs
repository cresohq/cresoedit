//! Reading a `config.toml` that does not deserialize as a whole: every value that this version
//! cannot use falls back to its default, every other setting is kept, and the caller learns
//! which keys were ignored so it can tell the user.

use std::path::PathBuf;

use toml::{Table, Value};

use super::AppConfig;
use crate::CoreError;

/// Old key names that serde still reads as aliases. A salvaged file is rebuilt on top of the
/// defaults, which already hold the new name, so an alias would count as a duplicate field.
const ALIASES: &[(&str, &str)] = &[("git_file_display", "file_display")];

/// Settings read from `config.toml`, with what the user should hear about the file.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedConfig {
    /// The settings to use.
    pub config: AppConfig,
    /// Set when part or all of the file was ignored.
    pub notice: Option<ConfigNotice>,
    /// There is no settings file yet: the first start for this user.
    pub first_start: bool,
}

/// What CresoEdit tells the user about a `config.toml` it could not use in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigNotice {
    /// These keys (`remote.port`, `git_profiles[1]`) had invalid values and use their defaults;
    /// every other setting was kept.
    IgnoredKeys(Vec<String>),
    /// The file could not be used at all, so CresoEdit started with default settings.
    Reset {
        /// Why the file was unusable (see [`ConfigNotice::reason`]).
        reason: String,
        /// The copy of the unusable file, when one could be written.
        backup: Option<PathBuf>,
    },
    /// The file saved in the editor could not be used, so the current settings stay.
    NotApplied {
        /// Why the file was unusable (see [`ConfigNotice::reason`]).
        reason: String,
    },
}

impl ConfigNotice {
    /// Why a `config.toml` could not be used, as the end of the sentence "… because …".
    #[must_use]
    pub fn reason(err: &CoreError) -> String {
        match err {
            CoreError::ConfigDeserialize(err) => {
                format!("it is not valid TOML ({})", err.message().trim())
            }
            CoreError::UnsupportedSchema { found, .. } => {
                format!("this version does not support schema_version {found}")
            }
            CoreError::Io(err) => format!("it could not be read ({err})"),
            other => other.to_string(),
        }
    }

    /// The message shown to the user.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::IgnoredKeys(keys) => match keys.as_slice() {
                [key] => {
                    format!("Ignored an invalid value in config.toml: {key}. It uses its default.")
                }
                keys => format!(
                    "Ignored invalid values in config.toml: {}. They use their defaults.",
                    keys.join(", ")
                ),
            },
            Self::Reset { reason, backup } => {
                let copy = backup
                    .as_deref()
                    .and_then(|path| path.file_name())
                    .map_or_else(String::new, |name| {
                        format!(" A copy was saved as {}.", name.to_string_lossy())
                    });
                format!(
                    "config.toml was not used because {reason}. CresoEdit started with default settings.{copy}"
                )
            }
            Self::NotApplied { reason } => {
                format!("config.toml was not applied because {reason}. The previous settings stay.")
            }
        }
    }
}

/// Rebuilds the settings from `user`, value by value, on top of the defaults. Returns the
/// settings and the keys whose values could not be used.
pub(super) fn salvage(mut user: Table) -> (AppConfig, Vec<String>) {
    for (alias, name) in ALIASES {
        if !user.contains_key(*name)
            && let Some(value) = user.remove(*alias)
        {
            user.insert((*name).to_owned(), value);
        }
    }
    let mut root = Table::try_from(AppConfig::default()).unwrap_or_default();
    let mut ignored = Vec::new();
    let mut path = Vec::new();
    for (key, value) in user {
        path.push(key);
        merge(&mut root, &mut path, value, &mut ignored);
        path.pop();
    }
    let config = deserialize(&root).unwrap_or_default();
    (config, ignored)
}

/// Puts `value` at `path` in `root` when the settings still read with it. A table or array that
/// does not is rebuilt entry by entry, so only its invalid entries are dropped.
fn merge(root: &mut Table, path: &mut Vec<String>, value: Value, ignored: &mut Vec<String>) {
    let previous = replace(root, path, Some(value.clone()));
    if deserialize(root).is_some() {
        return;
    }
    match value {
        Value::Table(entries) => {
            let base = match &previous {
                Some(Value::Table(table)) => table.clone(),
                _ => Table::new(),
            };
            replace(root, path, Some(Value::Table(base)));
            if deserialize(root).is_none() {
                replace(root, path, previous);
                ignored.push(dotted(path));
                return;
            }
            for (key, value) in entries {
                path.push(key);
                merge(root, path, value, ignored);
                path.pop();
            }
        }
        Value::Array(items) => {
            replace(root, path, Some(Value::Array(Vec::new())));
            if deserialize(root).is_none() {
                replace(root, path, previous);
                ignored.push(dotted(path));
                return;
            }
            for (index, item) in items.into_iter().enumerate() {
                if !push_if_valid(root, path, item) {
                    ignored.push(format!("{}[{index}]", dotted(path)));
                }
            }
        }
        _ => {
            replace(root, path, previous);
            ignored.push(dotted(path));
        }
    }
}

/// Appends `item` to the array at `path` and keeps it when the settings still read.
fn push_if_valid(root: &mut Table, path: &[String], item: Value) -> bool {
    let Some(Value::Array(items)) = slot(root, path) else {
        return false;
    };
    items.push(item);
    if deserialize(root).is_some() {
        return true;
    }
    if let Some(Value::Array(items)) = slot(root, path) {
        items.pop();
    }
    false
}

/// The value at `path`, when every parent on the way is a table.
fn slot<'a>(root: &'a mut Table, path: &[String]) -> Option<&'a mut Value> {
    let (last, parents) = path.split_last()?;
    let mut table = root;
    for key in parents {
        table = table.get_mut(key)?.as_table_mut()?;
    }
    table.get_mut(last)
}

/// Sets (`Some`) or removes (`None`) the value at `path` and returns the one it replaced.
fn replace(root: &mut Table, path: &[String], value: Option<Value>) -> Option<Value> {
    let (last, parents) = path.split_last()?;
    let mut table = root;
    for key in parents {
        table = table.get_mut(key)?.as_table_mut()?;
    }
    match value {
        Some(value) => table.insert(last.clone(), value),
        None => table.remove(last),
    }
}

fn deserialize(root: &Table) -> Option<AppConfig> {
    Value::Table(root.clone()).try_into().ok()
}

fn dotted(path: &[String]) -> String {
    path.join(".")
}

#[cfg(test)]
mod tests;
