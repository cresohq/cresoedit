//! Changes the delegation settings in `config.toml` and nothing else in the file.
//!
//! `cresocli` has no running copy of the settings to merge with, so it edits the document itself:
//! every other section, comments, and entries only a newer version knows stay as they are.

use std::fs;
use std::io;
use std::path::Path;

use toml::Table;
use toml_edit::{Array, DocumentMut, InlineTable, Item, TableLike, Value};

use super::AppConfig;
use crate::agent_delegation::{AgentDelegationSettings, DelegationTarget};
use crate::{CoreError, atomic_write, with_settings_lock};

const SECTION: &str = "agent_delegation";
const ENABLED: &str = "enabled";
const TARGETS: &str = "targets";
/// The fields of a target this version writes; every other one belongs to a newer version.
const TARGET_FIELDS: [&str; 6] = ["enabled", "provider", "profile", "model", "roles", "effort"];

/// Changes the delegation switch and the allowed agents in the `config.toml` at `path`.
///
/// Blocking I/O. The other delegation settings are for reading only: changes to them are not
/// saved. An error of `change` or an unusable file leaves the file untouched.
///
/// # Errors
///
/// The error of `change`, or a [`CoreError`] when the file cannot be read or written.
pub fn edit_agent_delegation<T, E: From<CoreError>>(
    path: &Path,
    change: impl FnOnce(&mut AgentDelegationSettings) -> Result<T, E>,
) -> Result<T, E> {
    with_settings_lock(path, || {
        // A file that does not exist yet reads as empty; any other unusable one is an error.
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(CoreError::from(err).into()),
        };
        let before = AppConfig::load_checked(path)?.config.agent_delegation;
        let mut after = before.clone();
        let answer = change(&mut after)?;
        if after != before {
            let edited = edit_text(&text, &before, &after)?;
            atomic_write(path, edited.as_bytes()).map_err(E::from)?;
        }
        Ok(answer)
    })
}

fn edit_text(
    text: &str,
    before: &AgentDelegationSettings,
    after: &AgentDelegationSettings,
) -> Result<String, CoreError> {
    let mut document: DocumentMut = text.parse().map_err(|err| invalid(&err))?;
    let section = document
        .entry(SECTION)
        .or_insert_with(|| Item::Table(toml_edit::Table::new()))
        .as_table_like_mut()
        .ok_or_else(|| invalid(&"agent_delegation in config.toml is not a table"))?;
    if after.enabled != before.enabled {
        set(section, ENABLED, after.enabled.into());
    }
    if after.targets != before.targets {
        let stored = stored_targets(section.get(TARGETS))?;
        let targets = merge_targets(stored, &before.targets, &after.targets)?;
        set(section, TARGETS, Value::Array(targets));
    }
    let edited = document.to_string();
    // The app must read back exactly what was asked for.
    let read: Table = toml::from_str(&edited)?;
    let targets = read
        .get(SECTION)
        .and_then(|section| section.get(TARGETS))
        .and_then(toml::Value::as_array)
        .map_or(0, Vec::len);
    if targets < after.targets.len() {
        return Err(invalid(&"the changed config.toml did not read back"));
    }
    Ok(edited)
}

fn invalid(reason: &impl ToString) -> CoreError {
    io::Error::new(io::ErrorKind::InvalidData, reason.to_string()).into()
}

/// Replaces a value but keeps the comment behind it.
fn set(table: &mut dyn TableLike, key: &str, mut value: Value) {
    if let Some(old) = table.get(key).and_then(Item::as_value) {
        *value.decor_mut() = old.decor().clone();
    }
    table.insert(key, Item::Value(value));
}

/// A target as written in the file, with its reading when this version understands it.
struct StoredTarget {
    value: Value,
    target: Option<DelegationTarget>,
}

fn stored_targets(item: Option<&Item>) -> Result<Vec<StoredTarget>, CoreError> {
    let values: Vec<Value> = match item {
        Some(Item::ArrayOfTables(tables)) => tables
            .iter()
            .map(|table| Value::InlineTable(table.clone().into_inline_table()))
            .collect(),
        Some(Item::Value(Value::Array(items))) => items.iter().cloned().collect(),
        None | Some(Item::None) => Vec::new(),
        Some(_) => {
            return Err(invalid(
                &"agent_delegation.targets in config.toml is not a list",
            ));
        }
    };
    Ok(values
        .into_iter()
        .map(|value| {
            let target = value
                .as_inline_table()
                .and_then(|table| {
                    crate::toml_text::read::<DelegationTarget>(&table_text(table)).ok()
                })
                .map(|mut target| {
                    target.sanitize();
                    target
                });
            StoredTarget { value, target }
        })
        .collect())
}

fn table_text(table: &InlineTable) -> String {
    let mut document = DocumentMut::new();
    for (key, value) in table {
        document.insert(key, Item::Value(value.clone()));
    }
    document.to_string()
}

/// The targets of `after` with what a newer version stored about them, followed by the entries
/// this version does not list: ones it cannot read, repeats of an agent, or ones over the limit.
fn merge_targets(
    mut stored: Vec<StoredTarget>,
    before: &[DelegationTarget],
    after: &[DelegationTarget],
) -> Result<Array, CoreError> {
    let mut merged = Array::new();
    let mut removed: Vec<&DelegationTarget> = before.iter().collect();
    for (index, target) in after.iter().enumerate() {
        // Changed targets keep their place; after a removal the others are unchanged.
        let origin = before
            .iter()
            .find(|known| known.same_agent(target))
            .or_else(|| before.get(index).filter(|_| before.len() == after.len()));
        if let Some(origin) = origin {
            removed.retain(|known| !known.same_agent(origin));
        }
        let position = origin.and_then(|origin| {
            stored.iter().position(|entry| {
                entry
                    .target
                    .as_ref()
                    .is_some_and(|known| known.same_agent(origin))
            })
        });
        let mut table = match position.map(|at| stored.remove(at).value) {
            Some(Value::InlineTable(table)) => table,
            _ => InlineTable::new(),
        };
        for field in TARGET_FIELDS {
            table.remove(field);
        }
        let fields: DocumentMut =
            toml_edit::ser::to_document(target).map_err(|err| invalid(&err))?;
        for (key, item) in fields.iter() {
            if let Ok(value) = item.clone().into_value() {
                table.insert(key, value);
            }
        }
        table.fmt();
        merged.push(table);
    }
    for entry in stored {
        // Removing an agent also removes its repeats, or it would still be allowed.
        let gone = entry
            .target
            .is_some_and(|target| removed.iter().any(|known| known.same_agent(&target)));
        if !gone {
            merged.push(entry.value);
        }
    }
    merged.fmt();
    Ok(merged)
}

#[cfg(test)]
mod tests;
