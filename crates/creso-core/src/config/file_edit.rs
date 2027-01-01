//! Changes single values in the text of `config.toml`.
//!
//! `cresocli` has no running copy of the settings to merge with, so it edits the document itself:
//! every other section, comments, and entries only a newer version knows stay as they are.

mod delegation;
mod remote;

use std::fs;
use std::io;
use std::path::Path;

use toml_edit::{DocumentMut, Item, TableLike, Value};

use crate::CoreError;

pub use delegation::edit_agent_delegation;
pub use remote::turn_remote_access;

/// A file that does not exist yet reads as empty; any other unusable one is an error.
fn read_text(path: &Path) -> Result<String, CoreError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(err.into()),
    }
}

fn invalid(reason: &impl ToString) -> CoreError {
    io::Error::new(io::ErrorKind::InvalidData, reason.to_string()).into()
}

/// The section `name`, which is added when it is missing.
fn section<'a>(
    document: &'a mut DocumentMut,
    name: &str,
) -> Result<&'a mut dyn TableLike, CoreError> {
    document
        .entry(name)
        .or_insert_with(|| Item::Table(toml_edit::Table::new()))
        .as_table_like_mut()
        .ok_or_else(|| invalid(&format!("{name} in config.toml is not a table")))
}

/// Writes down what a new setup starts with and a file without it does not have.
fn start_file(document: &mut DocumentMut) -> Result<(), CoreError> {
    let on = crate::RemoteAccessConfig::default().connect_devices;
    set(section(document, "remote")?, "connect_devices", on.into());
    Ok(())
}

/// Replaces a value but keeps the comment behind it.
fn set(table: &mut dyn TableLike, key: &str, mut value: Value) {
    if let Some(old) = table.get(key).and_then(Item::as_value) {
        *value.decor_mut() = old.decor().clone();
    }
    table.insert(key, Item::Value(value));
}
