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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{text, trimmed_text};

    #[test]
    fn empty_and_other_values_count_as_missing() {
        let value =
            json!({ "name": " ls ", "empty": "", "blank": " \n", "number": 7, "null": null });
        for (key, as_sent, trimmed) in [
            ("name", Some(" ls "), Some("ls")),
            ("blank", Some(" \n"), None),
            ("empty", None, None),
            ("number", None, None),
            ("null", None, None),
            ("absent", None, None),
        ] {
            assert_eq!(text(&value, key), as_sent, "{key}");
            assert_eq!(trimmed_text(&value, key), trimmed, "{key}");
        }
        assert_eq!(text(&json!("ls"), "name"), None);
    }
}
