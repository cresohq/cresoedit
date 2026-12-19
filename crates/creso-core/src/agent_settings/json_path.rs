//! Reading and replacing one value of a serializable settings struct by a dotted key
//! (`terminal.font_size`), checked by deserializing the result into the struct again.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The value at dotted `key` in `tree`, if present.
#[must_use]
pub fn get_path<'a>(tree: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.')
        .try_fold(tree, |node, part| node.as_object()?.get(part))
}

/// Replaces the value at dotted `key` in `tree`. Every parent must be an object already; the
/// last part may be new (for maps such as `formatters`).
///
/// # Errors
///
/// Returns a message when a parent is missing or not an object.
pub fn set_path(tree: &mut Value, key: &str, value: Value) -> Result<(), String> {
    let mut parts = key.split('.').peekable();
    let mut node = tree;
    while let Some(part) = parts.next() {
        if part.is_empty() {
            return Err(format!("`{key}` is not a valid key."));
        }
        let object = node
            .as_object_mut()
            .ok_or_else(|| format!("`{key}` does not name a setting."))?;
        if parts.peek().is_none() {
            object.insert(part.to_owned(), value);
            return Ok(());
        }
        node = object
            .get_mut(part)
            .ok_or_else(|| format!("`{key}` does not name a setting."))?;
    }
    Err(format!("`{key}` is not a valid key."))
}

/// Whether two JSON values are equal, comparing numbers by value (`14` equals `14.0`, and an
/// `f32` round trip is close enough).
#[must_use]
pub fn values_match(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-6 * a.abs().max(1.0),
            _ => a == b,
        },
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_match(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| values_match(a, b)))
        }
        _ => left == right,
    }
}

/// `current` with the value at `key` replaced by `value`, after `normalize` (clamping) ran.
///
/// The change is accepted only when reading `key` back gives `value`: a wrong type fails to
/// deserialize, an unknown field of a struct disappears, and a value outside its range is
/// clamped to another one. All three are refused.
///
/// # Errors
///
/// Returns a message for the agent explaining why the value is not accepted.
pub fn patch<T: Serialize + DeserializeOwned>(
    current: &T,
    key: &str,
    value: &Value,
    normalize: impl FnOnce(&mut T),
) -> Result<T, String> {
    let mut tree = serde_json::to_value(current).map_err(|err| err.to_string())?;
    set_path(&mut tree, key, value.clone())?;
    let mut next: T = serde_json::from_value(tree).map_err(|err| short_error(&err))?;
    normalize(&mut next);
    let after = serde_json::to_value(&next).map_err(|err| err.to_string())?;
    match get_path(&after, key) {
        Some(stored) if values_match(stored, value) => Ok(next),
        Some(stored) => Err(format!(
            "the value is outside the allowed range (it would be stored as {stored})."
        )),
        // Empty maps and lists are left out of the serialized struct.
        None if is_empty(value) => Ok(next),
        None => Err(format!("`{key}` does not name a setting.")),
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// The first line of a serde error, without the struct path noise after it.
fn short_error(err: &serde_json::Error) -> String {
    let text = err.to_string();
    text.lines().next().unwrap_or_default().to_owned()
}
