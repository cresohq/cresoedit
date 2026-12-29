//! MCP servers handed to an agent CLI when a chat session starts.
//!
//! CresoEdit is no MCP client: it only passes how to start each server. ACP agents receive them
//! as `mcpServers` in `session/new` and `session/load`, Codex as `mcp_servers.<key>` overrides in
//! the `config` of `thread/start` and `thread/resume`. The agent starts the servers itself.
//!
//! Environment values may hold secrets (API tokens from extension settings). They are never
//! written to logs: [`McpServer`]'s `Debug` hides them, and [`redact_message`] removes them from
//! traced JSON-RPC messages.

use std::fmt;

use serde_json::{Map, Value, json};

/// Replaces an environment value in traced messages and `Debug` output.
const REDACTED: &str = "[redacted]";

/// How an agent starts one MCP server over stdio.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpServer {
    /// Name the agent knows the server by (its tools are named after it). Lowercase letters,
    /// digits and underscores, unique within one session.
    pub key: String,
    /// Program to start: an absolute path, or a name the agent looks up in its `PATH`.
    pub command: String,
    /// Arguments of the program.
    pub args: Vec<String>,
    /// Environment variables set for the server, in addition to the agent's own.
    pub env: Vec<(String, String)>,
    /// How long one tool call may take, for agents that limit it per server (Codex).
    pub tool_timeout_secs: Option<u64>,
}

impl fmt::Debug for McpServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env: Vec<_> = self
            .env
            .iter()
            .map(|(name, _)| format!("{name}={REDACTED}"))
            .collect();
        f.debug_struct("McpServer")
            .field("key", &self.key)
            .field("command", &self.command)
            .field("args", &self.args)
            .field("env", &env)
            .field("tool_timeout_secs", &self.tool_timeout_secs)
            .finish()
    }
}

/// `mcpServers` of ACP `session/new` and `session/load`: stdio servers, which every ACP agent
/// supports. An agent without MCP support ignores them.
pub(crate) fn acp_mcp_servers(servers: &[McpServer]) -> Value {
    Value::Array(
        servers
            .iter()
            .map(|server| {
                json!({
                    "name": server.key,
                    "command": server.command,
                    "args": server.args,
                    "env": server
                        .env
                        .iter()
                        .map(|(name, value)| json!({ "name": name, "value": value }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// Codex `config` overrides that add `servers` to the user's own `mcp_servers` table.
pub(crate) fn codex_mcp_config(servers: &[McpServer]) -> Map<String, Value> {
    servers
        .iter()
        .map(|server| {
            let env: Map<String, Value> = server
                .env
                .iter()
                .map(|(name, value)| (name.clone(), Value::String(value.clone())))
                .collect();
            let mut entry = json!({ "command": server.command, "args": server.args, "env": env });
            if let (Some(timeout), Some(object)) = (server.tool_timeout_secs, entry.as_object_mut())
            {
                object.insert(String::from("tool_timeout_sec"), json!(timeout));
            }
            (format!("mcp_servers.{}", server.key), entry)
        })
        .collect()
}

/// A copy of an outgoing JSON-RPC message with every MCP server environment value replaced,
/// or `None` when the message carries none.
pub(crate) fn redact_message(message: &Value) -> Option<Value> {
    let params = message.get("params")?;
    let acp = params
        .get("mcpServers")
        .and_then(Value::as_array)
        .is_some_and(|servers| servers.iter().any(|server| server.get("env").is_some()));
    let codex = params
        .get("config")
        .and_then(Value::as_object)
        .is_some_and(|config| config.keys().any(|key| key.starts_with("mcp_servers.")));
    if !acp && !codex {
        return None;
    }
    let mut copy = message.clone();
    let params = copy.get_mut("params")?;
    if let Some(servers) = params.get_mut("mcpServers").and_then(Value::as_array_mut) {
        for variable in servers
            .iter_mut()
            .filter_map(|server| server.get_mut("env").and_then(Value::as_array_mut))
            .flatten()
        {
            if let Some(value) = variable.get_mut("value") {
                *value = json!(REDACTED);
            }
        }
    }
    if let Some(config) = params.get_mut("config").and_then(Value::as_object_mut) {
        for (_, server) in config
            .iter_mut()
            .filter(|(key, _)| key.starts_with("mcp_servers."))
        {
            if let Some(env) = server.get_mut("env").and_then(Value::as_object_mut) {
                env.values_mut().for_each(|value| *value = json!(REDACTED));
            }
        }
    }
    Some(copy)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{McpServer, acp_mcp_servers, codex_mcp_config, redact_message};

    fn server() -> McpServer {
        McpServer {
            key: String::from("joplin_notes"),
            command: String::from("/cache/ext-1"),
            args: vec![String::from("mcp")],
            env: vec![(String::from("TOKEN"), String::from("s3cret"))],
            tool_timeout_secs: None,
        }
    }

    #[test]
    fn acp_servers_use_stdio_entries() {
        assert_eq!(
            acp_mcp_servers(&[server()]),
            json!([{
                "name": "joplin_notes",
                "command": "/cache/ext-1",
                "args": ["mcp"],
                "env": [{ "name": "TOKEN", "value": "s3cret" }],
            }])
        );
        assert_eq!(acp_mcp_servers(&[]), json!([]));
    }

    #[test]
    fn codex_servers_are_dotted_overrides() {
        let config = codex_mcp_config(&[server()]);
        assert_eq!(
            config.get("mcp_servers.joplin_notes"),
            Some(
                &json!({ "command": "/cache/ext-1", "args": ["mcp"], "env": { "TOKEN": "s3cret" } })
            )
        );
        assert!(codex_mcp_config(&[]).is_empty());
        let slow = McpServer {
            tool_timeout_secs: Some(960),
            ..server()
        };
        assert_eq!(
            codex_mcp_config(&[slow])
                .get("mcp_servers.joplin_notes")
                .and_then(|entry| entry.get("tool_timeout_sec")),
            Some(&json!(960))
        );
    }

    #[test]
    fn secrets_never_reach_debug_or_traced_messages() {
        let debug = format!("{:?}", server());
        assert!(!debug.contains("s3cret") && debug.contains("TOKEN"));

        let acp = json!({ "method": "session/new", "params": { "mcpServers": acp_mcp_servers(&[server()]) } });
        let redacted = redact_message(&acp).map(|value| value.to_string());
        assert!(
            redacted
                .as_deref()
                .is_some_and(|text| !text.contains("s3cret"))
        );

        let codex = json!({ "method": "thread/start", "params": { "config": codex_mcp_config(&[server()]) } });
        let redacted = redact_message(&codex).map(|value| value.to_string());
        assert!(
            redacted
                .as_deref()
                .is_some_and(|text| !text.contains("s3cret") && text.contains("TOKEN"))
        );

        let plain = json!({ "method": "session/new", "params": { "mcpServers": [] } });
        assert_eq!(redact_message(&plain), None);
    }
}
