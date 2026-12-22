//! A minimal MCP server over stdio for `[[mcp_servers]]` contributions.
//!
//! CresoEdit does not talk MCP itself: it tells the agent CLI of a chat how to start the server
//! (the extension's executable with the declared `args`), and the agent exchanges JSON-RPC lines
//! with it on stdin and stdout. [`serve`] answers `initialize`, `ping`, `tools/list` and
//! `tools/call`, which is enough for tools. Values from the extension's settings arrive as the
//! environment variables the manifest maps them to.
//!
//! ```no_run
//! use creso_extension_api::mcp::{self, Tool, ToolResult};
//! use serde_json::{Value, json};
//!
//! let tools = [Tool::new(
//!     "echo",
//!     "Returns the text it gets.",
//!     json!({ "type": "object", "properties": { "text": { "type": "string" } } }),
//! )];
//! let served = mcp::serve("example", "1.0.0", &tools, |_name, arguments| {
//!     ToolResult::text(arguments.get("text").and_then(Value::as_str).unwrap_or_default())
//! });
//! # drop(served);
//! ```

use std::io::{self, BufRead as _, Write as _};

use serde::Serialize;
use serde_json::{Value, json};

/// MCP protocol revision answered when the client asks for none.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// One tool the server offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Tool {
    /// Name the agent calls the tool by.
    pub name: String,
    /// What the tool does, for the model.
    pub description: String,
    /// JSON schema of the arguments.
    pub input_schema: Value,
}

/// What a tool call returns.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolResult {
    /// Text shown to the model.
    pub text: String,
    /// Whether the call failed; the model sees the text as the error.
    pub is_error: bool,
}

impl Tool {
    /// A tool `name` that takes arguments described by the JSON schema `input_schema`.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
        }
    }
}

impl ToolResult {
    /// A successful result.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    /// A failed call.
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

/// Serves `tools` on stdin and stdout until stdin closes. `call` runs a tool by name with its
/// arguments.
///
/// # Errors
/// Fails when stdin or stdout fail.
pub fn serve(
    name: &str,
    version: &str,
    tools: &[Tool],
    mut call: impl FnMut(&str, &Value) -> ToolResult,
) -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if let Some(reply) = handle(name, version, tools, &line, &mut call) {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

/// The reply to one JSON-RPC line, or `None` for notifications and blank lines.
pub fn handle(
    name: &str,
    version: &str,
    tools: &[Tool],
    line: &str,
    call: &mut impl FnMut(&str, &Value) -> ToolResult,
) -> Option<Value> {
    if line.trim().is_empty() {
        return None;
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(error(&Value::Null, -32700, "Parse error"));
    };
    // Notifications carry no id and get no reply.
    let id = message.get("id")?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": name, "version": version },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools }),
        "tools/call" => {
            let Some(tool) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, -32602, "Missing tool name"));
            };
            if !tools.iter().any(|known| known.name == tool) {
                return Some(error(id, -32602, "Unknown tool"));
            }
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = call(tool, &arguments);
            json!({
                "content": [{ "type": "text", "text": result.text }],
                "isError": result.is_error,
            })
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Tool, ToolResult, handle};

    fn reply(line: &str) -> Option<Value> {
        let tools = [Tool::new("echo", "Echo", json!({ "type": "object" }))];
        handle("t", "1.0.0", &tools, line, &mut |_, arguments| {
            ToolResult::text(arguments.get("text").and_then(Value::as_str).unwrap_or(""))
        })
    }

    #[test]
    fn answers_the_tool_methods() {
        let init = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        );
        assert_eq!(
            init.as_ref()
                .and_then(|v| v.pointer("/result/protocolVersion")),
            Some(&json!("2025-03-26"))
        );
        assert_eq!(
            reply(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            None
        );
        let list = reply(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        assert_eq!(
            list.as_ref()
                .and_then(|v| v.pointer("/result/tools/0/inputSchema/type")),
            Some(&json!("object"))
        );
        let called = reply(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"text":"hi"}}}"#,
        );
        assert_eq!(
            called
                .as_ref()
                .and_then(|v| v.pointer("/result/content/0/text")),
            Some(&json!("hi"))
        );
    }

    #[test]
    fn rejects_unknown_methods_tools_and_garbage() {
        let unknown = reply(r#"{"jsonrpc":"2.0","id":4,"method":"resources/list"}"#);
        assert_eq!(
            unknown.as_ref().and_then(|v| v.pointer("/error/code")),
            Some(&json!(-32601))
        );
        let tool =
            reply(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nope"}}"#);
        assert_eq!(
            tool.as_ref().and_then(|v| v.pointer("/error/code")),
            Some(&json!(-32602))
        );
        let garbage = reply("not json");
        assert_eq!(
            garbage.as_ref().and_then(|v| v.pointer("/error/code")),
            Some(&json!(-32700))
        );
        assert_eq!(reply("  "), None);
    }
}
