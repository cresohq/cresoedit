//! The per-user registry (`HKEY_CURRENT_USER`) as setup uses it: a few string values under keys
//! it owns, and the user's `PATH`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::SetupError;

#[cfg(windows)]
mod user;
#[cfg(windows)]
pub use user::UserRegistry;

#[cfg(test)]
mod tests;

/// A registry value setup reads or writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    /// `REG_SZ`.
    Sz(String),
    /// `REG_EXPAND_SZ` (the user's `PATH`), kept unexpanded.
    ExpandSz(String),
    /// `REG_DWORD`.
    Dword(u32),
}

impl Value {
    /// The text of a string value, `None` for a number.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Sz(text) | Self::ExpandSz(text) => Some(text),
            Self::Dword(_) => None,
        }
    }
}

/// Keys are paths below `HKEY_CURRENT_USER` (`Software\Classes\…`); the name `""` is a key's
/// default value.
pub trait Registry {
    /// Reads a value, `None` when it or its key does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Registry`] when the registry cannot be read.
    fn get(&self, key: &str, name: &str) -> Result<Option<Value>, SetupError>;

    /// Writes a value, creating its key.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Registry`] when the value cannot be written.
    fn set(&mut self, key: &str, name: &str, value: &Value) -> Result<(), SetupError>;

    /// Deletes a value; a missing one is not an error.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Registry`] when the value exists but cannot be deleted.
    fn delete_value(&mut self, key: &str, name: &str) -> Result<(), SetupError>;

    /// Whether the key exists (with or without values).
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Registry`] when the registry cannot be read.
    fn key_exists(&self, key: &str) -> Result<bool, SetupError>;

    /// Deletes the key if it has neither values nor subkeys; otherwise, or when it is missing,
    /// does nothing. Setup never deletes a key with something in it.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Registry`] when the empty key cannot be deleted.
    fn delete_empty_key(&mut self, key: &str) -> Result<(), SetupError>;

    /// Tells other programs that the user's environment changed (a new `PATH`).
    fn announce_environment_change(&self) {}
}

/// Keys and their values, as one JSON file.
type Keys = BTreeMap<String, BTreeMap<String, Value>>;

/// A registry kept in a JSON file: the sandbox and the tests use it instead of the user's.
#[derive(Debug)]
pub struct FileRegistry {
    path: PathBuf,
    keys: Keys,
}

impl FileRegistry {
    /// Opens the file at `path`, or starts empty when it does not exist yet.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Registry`] when the file exists but cannot be read.
    pub fn open(path: &Path) -> Result<Self, SetupError> {
        let keys = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|err| SetupError::Registry(format!("{}: {err}", path.display())))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Keys::new(),
            Err(err) => return Err(SetupError::Registry(format!("{}: {err}", path.display()))),
        };
        Ok(Self {
            path: path.to_path_buf(),
            keys,
        })
    }

    /// Applies `change` and saves; when saving fails, the keys in memory go back to what the
    /// file still holds.
    fn change(&mut self, change: impl FnOnce(&mut Keys) -> bool) -> Result<(), SetupError> {
        let before = self.keys.clone();
        if !change(&mut self.keys) {
            return Ok(());
        }
        self.save().inspect_err(|_| self.keys = before)
    }

    /// Writes the keys through a sibling file and a rename, so a failure keeps the old file.
    fn save(&self) -> Result<(), SetupError> {
        let fail = |err: &dyn std::fmt::Display| {
            SetupError::Registry(format!("{}: {err}", self.path.display()))
        };
        let text = serde_json::to_vec_pretty(&self.keys).map_err(|err| fail(&err))?;
        let temp = self.path.with_extension("json.tmp");
        fs::write(&temp, text).map_err(|err| fail(&err))?;
        fs::rename(&temp, &self.path).map_err(|err| {
            let _ = fs::remove_file(&temp);
            fail(&err)
        })
    }
}

/// Registry key names do not depend on case.
fn key_id(key: &str) -> String {
    key.trim_matches('\\').to_lowercase()
}

impl Registry for FileRegistry {
    fn get(&self, key: &str, name: &str) -> Result<Option<Value>, SetupError> {
        Ok(self
            .keys
            .get(&key_id(key))
            .and_then(|values| values.get(&name.to_lowercase()))
            .cloned())
    }

    fn set(&mut self, key: &str, name: &str, value: &Value) -> Result<(), SetupError> {
        self.change(|keys| {
            keys.entry(key_id(key))
                .or_default()
                .insert(name.to_lowercase(), value.clone());
            true
        })
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<(), SetupError> {
        self.change(|keys| {
            keys.get_mut(&key_id(key))
                .and_then(|values| values.remove(&name.to_lowercase()))
                .is_some()
        })
    }

    fn key_exists(&self, key: &str) -> Result<bool, SetupError> {
        let id = key_id(key);
        let below = format!("{id}\\");
        Ok(self
            .keys
            .keys()
            .any(|other| *other == id || other.starts_with(&below)))
    }

    fn delete_empty_key(&mut self, key: &str) -> Result<(), SetupError> {
        let id = key_id(key);
        let below = format!("{id}\\");
        let has_subkeys = self.keys.keys().any(|other| other.starts_with(&below));
        let empty = self.keys.get(&id).is_some_and(BTreeMap::is_empty);
        self.change(|keys| empty && !has_subkeys && keys.remove(&id).is_some())
    }
}
