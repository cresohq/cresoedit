//! Small JSON patches that turn one chat state into the next (applied by `web/chat_live.js`).
//!
//! A patch is an object with one of these shapes:
//! - `{"v": value}` replaces the value,
//! - `{"a": "text"}` appends to a string,
//! - `{"o": {key: patch}, "x": [key]}` patches keys of an object and removes others,
//! - `{"n": len, "l": [[index, patch]]}` cuts or grows an array to `len` and patches entries.

use serde_json::{Map, Value, json};

/// The patch that replaces a value.
pub(super) fn replace(value: Value) -> Value {
    Value::Object(Map::from_iter([(String::from("v"), value)]))
}

/// The patch from `old` to `new`, or `None` when they are equal.
pub(super) fn diff(old: &Value, new: &Value) -> Option<Value> {
    if old == new {
        return None;
    }
    Some(match (old, new) {
        (Value::String(old), Value::String(new)) => match new.strip_prefix(old.as_str()) {
            Some(added) if !old.is_empty() => json!({ "a": added }),
            _ => replace(json!(new)),
        },
        (Value::Object(old), Value::Object(new)) => object_patch(diff_keys(old, new)),
        (Value::Array(old), Value::Array(new)) => {
            let entries = new
                .iter()
                .enumerate()
                .filter_map(|(index, value)| {
                    let patch = match old.get(index) {
                        Some(previous) => diff(previous, value)?,
                        None => replace(value.clone()),
                    };
                    Some((index, patch))
                })
                .collect::<Vec<_>>();
            array_patch(new.len(), &entries)
        }
        _ => replace(new.clone()),
    })
}

/// Changed keys with their patches, and the keys that are gone.
pub(super) type KeyChanges = (Map<String, Value>, Vec<String>);

pub(super) fn diff_keys(old: &Map<String, Value>, new: &Map<String, Value>) -> KeyChanges {
    let changed = new
        .iter()
        .filter_map(|(key, value)| {
            let patch = match old.get(key) {
                Some(previous) => diff(previous, value)?,
                None => replace(value.clone()),
            };
            Some((key.clone(), patch))
        })
        .collect();
    let removed = old
        .keys()
        .filter(|key| !new.contains_key(*key))
        .cloned()
        .collect();
    (changed, removed)
}

pub(super) fn object_patch((changed, removed): KeyChanges) -> Value {
    if removed.is_empty() {
        json!({ "o": changed })
    } else {
        json!({ "o": changed, "x": removed })
    }
}

pub(super) fn array_patch(len: usize, entries: &[(usize, Value)]) -> Value {
    json!({ "n": len, "l": entries })
}
