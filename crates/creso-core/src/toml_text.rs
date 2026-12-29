//! Reading the app's own TOML files.

use serde::de::DeserializeOwned;
use toml::{Table, Value};

/// Reads `text` by way of a [`Table`], like the readers that recover a damaged file
/// (`lenient`, `config::recovery`). `toml::from_str` would compile every settings type a second
/// time for a deserializer of its own.
///
/// # Errors
///
/// When `text` is not TOML or does not fit `T`. The latter names the key, not the line.
pub(crate) fn read<T: DeserializeOwned>(text: &str) -> Result<T, toml::de::Error> {
    Value::Table(toml::from_str::<Table>(text)?).try_into()
}
