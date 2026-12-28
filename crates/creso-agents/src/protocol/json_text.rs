//! Reading optional texts from the JSON agents send. An empty text counts as missing.

use serde_json::Value;

/// The text in `value[key]` as sent.
pub(super) fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// The text in `value[key]` without surrounding white space.
pub(super) fn trimmed_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    text(value, key)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}
