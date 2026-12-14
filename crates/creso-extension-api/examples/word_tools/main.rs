//! Word Tools: an MCP server for agent chats with one tool, `count_words`.
//!
//! CresoEdit never starts it itself: when the user turns the server on under Settings →
//! Extensions, new agent chats start `word_tools mcp`, and the agent calls the tool. The
//! `max-words` setting arrives as `WORD_TOOLS_MAX` (see `extension.toml`).

use creso_extension_api::mcp::{self, Tool, ToolResult};
use serde_json::{Value, json};

/// Counts the words of `arguments.text`, refusing texts longer than `max` words.
fn count_words(arguments: &Value, max: usize) -> ToolResult {
    let Some(text) = arguments.get("text").and_then(Value::as_str) else {
        return ToolResult::error("Pass the text as `text`.");
    };
    let words = text.split_whitespace().count();
    if words > max {
        return ToolResult::error(format!("The text has more than {max} words."));
    }
    ToolResult::text(format!("{words} words"))
}

fn main() -> std::io::Result<()> {
    if std::env::args().nth(1).as_deref() != Some("mcp") {
        return Ok(());
    }
    let max = std::env::var("WORD_TOOLS_MAX")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(10_000);
    let tools = [Tool {
        name: String::from("count_words"),
        description: String::from("Counts the words of a text."),
        input_schema: json!({
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "required": ["text"],
        }),
    }];
    mcp::serve("word-tools", "1.0.0", &tools, |_, arguments| {
        count_words(arguments, max)
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::count_words;

    #[test]
    fn counts_and_limits_words() {
        assert_eq!(
            count_words(&json!({ "text": "a b  c" }), 10).text,
            "3 words"
        );
        assert!(count_words(&json!({ "text": "a b c" }), 2).is_error);
        assert!(count_words(&json!({}), 2).is_error);
    }
}
