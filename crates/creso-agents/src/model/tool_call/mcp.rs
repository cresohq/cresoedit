//! Tool calls that go to an MCP server.

use serde::{Deserialize, Serialize};

/// The MCP server and tool behind a [`super::ToolCallInfo`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpCall {
    /// Server key as the agent knows it (for example `github` or an extension's server key).
    pub server: String,
    /// Tool name on that server (for example `list_issues`).
    pub tool: String,
    /// Arguments as compact JSON text, truncated when very long. Formatted for display only
    /// when the call is expanded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<String>,
    /// Result text of an update that does not name the tool: Claude's adapter sends the
    /// arguments and the result of a known call without its name. Merging moves it to the
    /// call's output, so it is never stored here.
    #[serde(skip)]
    pub result: Option<String>,
}

impl McpCall {
    /// Recognizes an MCP tool from the name an agent gives it: Claude's `mcp__<server>__<tool>`,
    /// or Gemini's `<tool> (<server> MCP Server)`.
    #[must_use]
    pub fn from_tool_name(name: &str) -> Option<Self> {
        let name = name.trim();
        let (server, tool) = if let Some(rest) = name.strip_prefix("mcp__") {
            rest.split_once("__")?
        } else {
            let rest = name.strip_suffix(" MCP Server)")?;
            let (tool, server) = rest.rsplit_once(" (")?;
            (server, tool)
        };
        let (server, tool) = (server.trim(), tool.trim());
        if server.is_empty() || tool.is_empty() || tool.contains(char::is_whitespace) {
            return None;
        }
        Some(Self {
            server: server.to_owned(),
            tool: tool.to_owned(),
            arguments: None,
            result: None,
        })
    }

    /// Whether the call names its server or tool. An update that only carries arguments or a
    /// result names neither, and only completes a call already known as an MCP call.
    #[must_use]
    pub const fn is_identified(&self) -> bool {
        !self.server.is_empty() || !self.tool.is_empty()
    }

    /// Applies a later update of the same call, keeping known arguments when it has none.
    pub fn merge(&mut self, incoming: Self) {
        if !incoming.server.is_empty() {
            self.server = incoming.server;
        }
        if !incoming.tool.is_empty() {
            self.tool = incoming.tool;
        }
        if incoming.arguments.is_some() {
            self.arguments = incoming.arguments;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::McpCall;

    fn call(server: &str, tool: &str) -> McpCall {
        McpCall {
            server: server.to_owned(),
            tool: tool.to_owned(),
            arguments: None,
            result: None,
        }
    }

    #[test]
    fn recognizes_claude_and_gemini_names() {
        assert_eq!(
            McpCall::from_tool_name("mcp__github__list_issues"),
            Some(call("github", "list_issues"))
        );
        assert_eq!(
            McpCall::from_tool_name("mcp__creso_server__get__state"),
            Some(call("creso_server", "get__state"))
        );
        assert_eq!(
            McpCall::from_tool_name("list_issues (github MCP Server)"),
            Some(call("github", "list_issues"))
        );
    }

    #[test]
    fn ignores_other_names() {
        for name in [
            "Read",
            "mcp__github",
            "mcp____tool",
            "mcp__github__",
            "Run cargo test (in crate MCP Server)",
            "",
        ] {
            assert_eq!(McpCall::from_tool_name(name), None, "{name}");
        }
    }

    #[test]
    fn merge_keeps_known_arguments() {
        let mut known = McpCall {
            arguments: Some(String::from("{\"a\":1}")),
            ..McpCall::default()
        };
        known.merge(call("github", "list_issues"));
        assert_eq!(known.server, "github");
        assert_eq!(known.arguments.as_deref(), Some("{\"a\":1}"));
    }

    #[test]
    fn one_name_is_enough_to_identify_a_call() {
        assert!(call("github", "").is_identified());
        assert!(call("", "list_issues").is_identified());
        assert!(!call("", "").is_identified());
    }
}
