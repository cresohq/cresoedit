//! Reading `projects.toml` value by value and keeping a copy of a damaged file.
//!
//! One project with a wrong type no longer fails the whole file: the damaged entry is skipped
//! and every other project is kept. Whenever something was skipped (or the file is not TOML at
//! all), the original bytes are copied beside the file before the next save can replace it.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use tracing::warn;

use super::{ProjectEntry, StoredProjectsFile};
use crate::ProjectError;

/// File name prefix of the copy kept from a damaged `projects.toml`.
pub(super) const BACKUP_PREFIX: &str = "projects-recovery-";

/// Result of reading `projects.toml` leniently.
#[derive(Debug, Default)]
pub(super) struct LenientFile {
    /// Every value that could be read.
    pub(super) file: StoredProjectsFile,
    /// Whether some value was skipped because it could not be read.
    pub(super) damaged: bool,
}

/// Parses `raw` as `projects.toml`, skipping projects, commit histories, and the active project
/// when one of them has an unexpected shape.
///
/// # Errors
///
/// Returns [`ProjectError`] if `raw` is not UTF-8 or not valid TOML.
pub(super) fn parse_lenient(raw: &[u8]) -> Result<LenientFile, ProjectError> {
    let text =
        std::str::from_utf8(raw).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let mut table: toml::Table = toml::from_str(text)?;
    let mut damaged = false;

    let active_project = table
        .remove("active_project")
        .and_then(|value| read_value::<PathBuf>(value, "active_project", &mut damaged));

    let mut projects = Vec::new();
    match table.remove("projects") {
        None => {}
        Some(toml::Value::Array(items)) => {
            for (index, item) in items.into_iter().enumerate() {
                match item.try_into::<ProjectEntry>() {
                    Ok(entry) => projects.push(entry),
                    Err(err) => {
                        warn!(index, %err, "Skipping a damaged project in projects.toml");
                        damaged = true;
                    }
                }
            }
        }
        Some(_) => {
            warn!("Skipping `projects` in projects.toml: it is not a list");
            damaged = true;
        }
    }

    let mut commit_messages = BTreeMap::new();
    match table.remove("commit_messages") {
        None => {}
        Some(toml::Value::Table(repos)) => {
            for (repo, messages) in repos {
                if let Some(messages) = read_value::<Vec<String>>(messages, &repo, &mut damaged) {
                    commit_messages.insert(PathBuf::from(repo), messages);
                }
            }
        }
        Some(_) => {
            warn!("Skipping `commit_messages` in projects.toml: it is not a table");
            damaged = true;
        }
    }

    Ok(LenientFile {
        file: StoredProjectsFile {
            active_project,
            projects,
            commit_messages,
        },
        damaged,
    })
}

fn read_value<T: DeserializeOwned>(value: toml::Value, key: &str, damaged: &mut bool) -> Option<T> {
    match value.try_into::<T>() {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            warn!(key, %err, "Skipping a damaged value in projects.toml");
            *damaged = true;
            None
        }
    }
}

/// Writes `raw` (the damaged `projects.toml`) to a new file beside `store_path` and returns its
/// path. An earlier backup is never overwritten.
///
/// # Errors
///
/// Returns [`ProjectError`] if the copy cannot be created or written.
pub(super) fn preserve_damaged(store_path: &Path, raw: &[u8]) -> Result<PathBuf, ProjectError> {
    let parent = store_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut backup = tempfile::Builder::new()
        .prefix(BACKUP_PREFIX)
        .suffix(".toml")
        .tempfile_in(parent)?;
    backup.write_all(raw)?;
    backup.as_file().sync_all()?;
    let (_, backup_path) = backup.keep().map_err(|err| err.error)?;
    warn!(path = %backup_path.display(), "Kept a copy of the damaged projects.toml");
    Ok(backup_path)
}

#[cfg(test)]
mod tests;
