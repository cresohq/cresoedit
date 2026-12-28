//! Reading saved TOML that a newer version wrote or that is damaged, without losing the rest.

use std::any::type_name;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use tracing::warn;

/// Reads a field; a value that does not parse reads as the default.
///
/// # Errors
///
/// Only when the TOML itself cannot be read, which the surrounding parse reports anyway.
pub fn value<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value.try_into().unwrap_or_else(|err| {
        warn!(%err, kind = type_name::<T>(), "Ignoring an unreadable saved value");
        T::default()
    }))
}

/// Reads a list entry by entry, leaving out each entry that does not parse.
///
/// # Errors
///
/// Only when the TOML itself cannot be read, which the surrounding parse reports anyway.
pub fn list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let values = Vec::<toml::Value>::deserialize(deserializer)?;
    Ok(values
        .into_iter()
        .filter_map(|value| {
            value
                .try_into()
                .map_err(|err| {
                    warn!(%err, kind = type_name::<T>(), "Leaving an unreadable saved entry out");
                })
                .ok()
        })
        .collect())
}
