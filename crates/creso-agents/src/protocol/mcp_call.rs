//! JSON helpers shared by the ACP and Codex mappings for MCP tool calls.

use serde_json::Value;

use super::{tool_output_preview, truncate_preview};

/// Longest arguments text kept per call, in characters.
const MAX_ARGUMENT_CHARS: usize = 4000;

/// Arguments of an MCP call as compact JSON text. `None` for `null` and empty objects.
pub(super) fn arguments_text(arguments: &Value) -> Option<String> {
    match arguments {
        Value::Null => None,
        Value::Object(map) if map.is_empty() => None,
        Value::String(text) => {
            let text = text.trim();
            (!text.is_empty() && text != "{}").then(|| truncate_preview(text, MAX_ARGUMENT_CHARS))
        }
        other => Some(truncate_preview(&other.to_string(), MAX_ARGUMENT_CHARS)),
    }
}

/// Preview of a tool result: plain text, the text of content blocks (also inside an MCP
/// result's `content`), or else the JSON.
pub(super) fn result_preview(val: &Value) -> String {
    if let Some(text) = val.as_str() {
        return tool_output_preview(text);
    }
    let blocks = val
        .as_array()
        .or_else(|| val.get("content").and_then(Value::as_array));
    let texts: Vec<&str> = blocks
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .collect();
    if !texts.is_empty() {
        return tool_output_preview(&texts.join("\n"));
    }
    let structured = val
        .get("structuredContent")
        .or_else(|| val.get("structured_content"))
        .filter(|value| !value.is_null());
    tool_output_preview(&structured.unwrap_or(val).to_string())
}

/// Error message of a failed MCP call: a string, or the `message` of an error object.
pub(super) fn error_message(error: &Value) -> Option<String> {
    error
        .as_str()
        .or_else(|| error.get("message").and_then(Value::as_str))
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(tool_output_preview)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{arguments_text, error_message, result_preview};

    #[test]
    fn arguments_are_compact_json() {
        assert_eq!(
            arguments_text(&json!({"limit": 3, "repo": "a/b"})).as_deref(),
            Some("{\"limit\":3,\"repo\":\"a/b\"}")
        );
        assert_eq!(arguments_text(&json!({})), None);
        assert_eq!(arguments_text(&json!(null)), None);
        assert_eq!(arguments_text(&json!("  ")), None);
        assert_eq!(arguments_text(&json!("x=1")).as_deref(), Some("x=1"));
    }

    #[test]
    fn long_arguments_are_truncated() {
        let long = "x".repeat(5000);
        let text = arguments_text(&json!({ "body": long })).unwrap_or_default();
        assert!(text.ends_with('…'));
        assert!(text.chars().count() <= 4001);
    }

    #[test]
    fn result_prefers_text_blocks() {
        assert_eq!(result_preview(&json!("done")), "done");
        assert_eq!(
            result_preview(&json!([{"type": "text", "text": "a"}, {"type": "text", "text": "b"}])),
            "a\nb"
        );
        assert_eq!(
            result_preview(&json!({"content": [{"type": "text", "text": "issue #1"}]})),
            "issue #1"
        );
        assert_eq!(
            result_preview(&json!({"content": [], "structuredContent": {"n": 1}})),
            "{\"n\":1}"
        );
        // Without any text, the JSON itself.
        assert_eq!(result_preview(&json!({"exit": 0})), "{\"exit\":0}");
    }

    #[test]
    fn error_message_reads_strings_and_objects() {
        assert_eq!(
            error_message(&json!({"message": "rate limited"})).as_deref(),
            Some("rate limited")
        );
        assert_eq!(error_message(&json!("boom")).as_deref(), Some("boom"));
        assert_eq!(error_message(&json!({"code": 1})), None);
    }
}
