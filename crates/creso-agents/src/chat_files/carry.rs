//! Keeps what a newer version saved in a chat and this one does not understand.

use std::collections::HashMap;

use serde_json::{Map, Value};

/// Puts everything of `old` that this version does not understand into `new`.
///
/// `understood` is `old` after reading and writing it with this version: what is missing or
/// different there was not understood. Unchanged parts of `new` become the parts of `old` again.
pub(super) fn carry(old: &Value, understood: &Value, new: &mut Value) {
    if new == understood {
        new.clone_from(old);
        return;
    }
    match (old, understood, new) {
        (Value::Object(old), Value::Object(understood), Value::Object(new)) => {
            carry_fields(old, understood, new);
        }
        (Value::Array(old), Value::Array(understood), Value::Array(new))
            if old.len() == understood.len() =>
        {
            carry_items(old, understood, new);
        }
        _ => {}
    }
}

pub(super) fn carry_fields(
    old: &Map<String, Value>,
    understood: &Map<String, Value>,
    new: &mut Map<String, Value>,
) {
    for (key, value) in old {
        match (understood.get(key), new.get_mut(key)) {
            (Some(understood), Some(new)) => carry(value, understood, new),
            (None, None) => {
                new.insert(key.clone(), value.clone());
            }
            // Changed to something this version knows, or removed on purpose.
            (None, Some(_)) | (Some(_), None) => {}
        }
    }
}

/// Items move when messages are removed, so they are found by their identity. Items without one
/// count as the same only when nothing in them changed.
fn carry_items(old: &[Value], understood: &[Value], new: &mut [Value]) {
    let mut by_identity = HashMap::new();
    for (index, item) in understood.iter().enumerate() {
        if let Some(identity) = identity(item) {
            by_identity.entry(identity).or_insert(index);
        }
    }
    for (index, item) in new.iter_mut().enumerate() {
        let known = understood.get(index);
        let same_place = known.is_some_and(|known| {
            known == &*item || identity(item).is_some_and(|own| identity(known) == Some(own))
        });
        let found = if same_place {
            Some(index)
        } else {
            identity(item).and_then(|identity| by_identity.get(&identity).copied())
        };
        if let Some(index) = found
            && let (Some(old), Some(understood)) = (old.get(index), understood.get(index))
        {
            carry(old, understood, item);
        }
    }
}

/// What makes a message, prompt, or tool call the same one. After going back in a chat, a message
/// number is used again, but not with the same role and time.
fn identity(item: &Value) -> Option<String> {
    let id = item.get("id").or_else(|| item.get("call_id"))?;
    let part = |key| item.get(key).unwrap_or(&Value::Null);
    Some(format!("{id} {} {}", part("role"), part("created_at_secs")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::carry;

    #[test]
    fn what_this_version_does_not_know_stays_where_it_belongs() {
        let cases = [
            (
                "an unknown field stays when a known one changes",
                (json!({"a": 1, "x": 9}), json!({"a": 1}), json!({"a": 2})),
                json!({"a": 2, "x": 9}),
            ),
            (
                "a value that was not understood stays when untouched",
                (
                    json!({"p": "future"}),
                    json!({"p": null}),
                    json!({"p": null}),
                ),
                json!({"p": "future"}),
            ),
            (
                "a known field that was cleared stays cleared",
                (
                    json!({"a": 1, "m": true}),
                    json!({"a": 1, "m": true}),
                    json!({"a": 1}),
                ),
                json!({"a": 1}),
            ),
            (
                "items keep their fields when an earlier one is removed",
                (
                    json!([{"id": 1, "x": 1}, {"id": 2, "x": 2}]),
                    json!([{"id": 1}, {"id": 2}]),
                    json!([{"id": 2, "text": "new"}]),
                ),
                json!([{"id": 2, "text": "new", "x": 2}]),
            ),
            (
                "a message number used again is another message",
                (
                    json!([{"id": 1, "created_at_secs": 5, "x": 1}]),
                    json!([{"id": 1, "created_at_secs": 5}]),
                    json!([{"id": 1, "created_at_secs": 6}]),
                ),
                json!([{"id": 1, "created_at_secs": 6}]),
            ),
        ];
        for (name, (old, understood, mut new), expected) in cases {
            carry(&old, &understood, &mut new);
            assert_eq!(new, expected, "{name}");
        }
    }
}
