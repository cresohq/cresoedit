//! Result lines read without a JSON tree: the value stays JSON text until the caller parses it
//! into the type it expects.
//!
//! A [`creso_extension_api::session::ExtensionMessage`] is internally tagged, so serde buffers
//! the whole message before it picks the variant, and its value becomes a
//! [`serde_json::Value`] that the caller converts once more. For a large answer (a page of grid
//! rows) each of those steps costs several times as much as parsing the typed value directly.

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

/// The value of a successful answer, as JSON text.
pub(super) type RawAnswer = Box<RawValue>;

#[derive(Deserialize)]
struct ResultLine<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    id: u64,
    #[serde(borrow, default)]
    value: Option<&'a RawValue>,
}

/// The id and value of `line` when it is a result message. `None` for every other message
/// (and for lines that are not valid results), which then take the general path.
pub(super) fn parse(line: &[u8]) -> Option<(u64, RawAnswer)> {
    let result: ResultLine<'_> = serde_json::from_slice(line).ok()?;
    if result.kind != "result" {
        return None;
    }
    let value = result.value.map_or_else(null, ToOwned::to_owned);
    Some((result.id, value))
}

/// `value` as JSON text.
pub(super) fn encode(value: &Value) -> Result<RawAnswer, serde_json::Error> {
    serde_json::value::to_raw_value(value)
}

/// A JSON `null`.
pub(super) fn null() -> RawAnswer {
    RawValue::NULL.to_owned()
}

#[cfg(test)]
mod tests {
    use creso_extension_api::session::ExtensionMessage;
    use serde_json::json;

    use super::*;

    #[test]
    fn results_keep_their_value_as_text() {
        let line = br#"{"type":"result","id":3,"value":{"rows":[{"cells":[]}]}}"#;
        let (id, value) = parse(line).unwrap_or_else(|| (0, null()));
        assert_eq!(id, 3);
        assert_eq!(value.get(), r#"{"rows":[{"cells":[]}]}"#);
    }

    #[test]
    fn a_missing_or_null_value_is_null() {
        for line in [
            &br#"{"type":"result","id":1}"#[..],
            br#"{"type":"result","id":1,"value":null}"#,
        ] {
            assert_eq!(
                parse(line).map(|(_, value)| value.get().to_owned()),
                Some("null".into())
            );
        }
    }

    #[test]
    fn other_messages_take_the_general_path() -> Result<(), serde_json::Error> {
        for message in [
            ExtensionMessage::Error {
                id: 1,
                message: "x".into(),
            },
            ExtensionMessage::Cancelled { id: 2 },
            ExtensionMessage::Refresh { view: "v".into() },
        ] {
            assert!(parse(&serde_json::to_vec(&message)?).is_none());
        }
        assert!(parse(b"{\"type\":\"result\"}").is_none());
        assert!(parse(b"not json").is_none());
        Ok(())
    }

    #[test]
    fn the_fast_path_agrees_with_the_message_type() -> Result<(), serde_json::Error> {
        let value = json!({"a": [1, "two", null], "b": {"c": true}});
        let line = serde_json::to_vec(&ExtensionMessage::Result {
            id: 9,
            value: value.clone(),
        })?;
        let parsed = parse(&line).map(|(id, raw)| (id, serde_json::from_str::<Value>(raw.get())));
        assert!(matches!(parsed, Some((9, Ok(read))) if read == value));
        assert_eq!(encode(&value)?.get(), serde_json::to_string(&value)?);
        Ok(())
    }
}
