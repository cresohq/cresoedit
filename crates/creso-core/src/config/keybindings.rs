//! `keybindings` in `config.toml`: the keys of each customized shortcut.
//!
//! In memory an action id maps to its list of keys ([`KeyOverrides`]). An empty list leaves the
//! action unbound; an action without an entry keeps its default keys.
//!
//! On disk a value of `keybindings` is either one key (`quick_open = "cmd-k"`, `""` for none) or
//! a list (`quick_open = ["cmd-t", "cmd-p"]`). Saving writes every action's first key as a
//! string and the further keys of an action with several in `extra_keybindings`:
//!
//! ```toml
//! keybindings = { quick_open = "cmd-t", zoom_in = "" }
//! extra_keybindings = { quick_open = ["cmd-p", "cmd-e"] }
//! ```
//!
//! Versions that know a single key per action read `keybindings` as strings and ignore the
//! unknown `extra_keybindings`, so they keep the first key instead of rejecting the whole file.

use std::collections::BTreeMap;

use serde::ser::SerializeMap as _;
use serde::{Deserialize, Deserializer, Serializer};
use toml::Value;
use tracing::warn;

/// Keys per shortcut action id. Each key is a keystroke string as GPUI writes it, with `cmd` or
/// `secondary` for the main modifier (`"cmd-shift-p"`, `"cmd-k cmd-0"`).
pub type KeyOverrides = BTreeMap<String, Vec<String>>;

/// The stored `extra_keybindings`.
pub(super) type ExtraKeys = BTreeMap<String, StoredKeys>;

/// One stored `keybindings` value: the old single string or a list.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum StoredKeys {
    One(String),
    Many(Vec<String>),
}

/// Trimmed keys without blanks and exact duplicates, in their order.
fn cleaned(keys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in keys {
        let key = key.trim();
        if !key.is_empty() && !out.iter().any(|kept| kept == key) {
            out.push(key.to_owned());
        }
    }
    out
}

/// Reads `keybindings`, accepting a string or a list per action.
pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<KeyOverrides, D::Error> {
    let stored = BTreeMap::<String, StoredKeys>::deserialize(deserializer)?;
    Ok(stored
        .into_iter()
        .map(|(id, keys)| {
            let keys = match keys {
                StoredKeys::One(key) => cleaned([key]),
                StoredKeys::Many(keys) => cleaned(keys),
            };
            (id, keys)
        })
        .collect())
}

/// Writes one string per action with at most one key (`""` for none) and a list otherwise.
/// `config.toml` itself is written by [`split_for_saving`] instead.
pub(super) fn serialize<S: Serializer>(
    overrides: &KeyOverrides,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(overrides.len()))?;
    for (id, keys) in overrides {
        match keys.as_slice() {
            [] => map.serialize_entry(id, "")?,
            [key] => map.serialize_entry(id, key)?,
            keys => map.serialize_entry(id, keys)?,
        }
    }
    map.end()
}

/// The further keys per action, each a string or a list, of a stored `extra_keybindings` value
/// (see the module docs). Since they only add keys, a malformed value is skipped with a warning
/// instead of rejecting the whole file.
pub(super) fn read_extra(stored: Option<Value>) -> ExtraKeys {
    stored
        .map(Value::try_into)
        .transpose()
        .unwrap_or_else(|err| {
            warn!(?err, "Ignoring malformed extra_keybindings in config.toml");
            None
        })
        .unwrap_or_default()
}

/// Appends the further keys of `extra` to the actions that were read with a single key. An
/// entry for an action without one (reset by a version that ignores `extra_keybindings`) is
/// dropped.
pub(super) fn merge_extra(overrides: &mut KeyOverrides, extra: ExtraKeys) {
    for (id, more) in extra {
        if let Some(keys) = overrides.get_mut(&id)
            && keys.len() == 1
        {
            let more = match more {
                StoredKeys::One(key) => vec![key],
                StoredKeys::Many(keys) => keys,
            };
            let merged = cleaned(keys.drain(..).chain(more));
            *keys = merged;
        }
    }
}

/// What `config.toml` stores for `overrides`: the first key of every action (`""` for none),
/// and the further keys of the actions with several.
pub(crate) fn split_for_saving(
    overrides: &KeyOverrides,
) -> (BTreeMap<&str, &str>, BTreeMap<&str, &[String]>) {
    let mut first = BTreeMap::new();
    let mut extra = BTreeMap::new();
    for (id, keys) in overrides {
        first.insert(id.as_str(), keys.first().map_or("", String::as_str));
        if let Some(more) = keys.get(1..).filter(|more| !more.is_empty()) {
            extra.insert(id.as_str(), more);
        }
    }
    (first, extra)
}

#[cfg(test)]
mod tests;
