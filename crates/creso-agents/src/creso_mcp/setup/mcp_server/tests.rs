use serde_json::{Value, json};

use super::super::super::ToolAccess;
use super::super::super::protocol::{server_instructions, tool_definitions_for};
use super::super::{ChangeRequest, MAX_TEXT_BYTES, parse_changes};
use super::{McpEnvRequest, McpServerScope};

fn parse_one(change: &Value) -> Result<ChangeRequest, String> {
    parse_changes(&json!({ "changes": [change] }))?
        .into_iter()
        .next()
        .ok_or_else(|| String::from("no change"))?
}

#[test]
fn parses_a_server_with_plain_and_secret_variables() -> Result<(), String> {
    let parsed = parse_one(&json!({
        "type": "mcp_server",
        "key": " postgres ",
        "command": "npx",
        "args": ["-y", "@modelcontextprotocol/server-postgres"],
        "env": [
            { "name": "PGHOST", "value": "localhost" },
            "PGPORT=5432",
            { "name": "PGPASSWORD", "secret": true },
        ],
    }))?;
    assert_eq!(
        parsed,
        ChangeRequest::McpServer {
            key: String::from("postgres"),
            command: String::from("npx"),
            args: vec![
                String::from("-y"),
                String::from("@modelcontextprotocol/server-postgres")
            ],
            env: vec![
                McpEnvRequest::Plain {
                    name: String::from("PGHOST"),
                    value: String::from("localhost"),
                },
                McpEnvRequest::Plain {
                    name: String::from("PGPORT"),
                    value: String::from("5432"),
                },
                McpEnvRequest::Secret {
                    name: String::from("PGPASSWORD"),
                },
            ],
            scope: McpServerScope::Project,
        }
    );
    assert_eq!(parsed.area(), "MCP server");
    Ok(())
}

#[test]
fn the_scope_defaults_to_the_project() -> Result<(), String> {
    let global = parse_one(&json!({
        "type": "mcp_server", "key": "fs", "command": "npx", "scope": "global",
    }))?;
    assert!(matches!(
        global,
        ChangeRequest::McpServer {
            scope: McpServerScope::Global,
            ..
        }
    ));
    let project = parse_one(&json!({ "type": "mcp_server", "key": "fs", "command": "npx" }))?;
    assert!(matches!(
        project,
        ChangeRequest::McpServer { scope: McpServerScope::Project, ref args, ref env, .. }
            if args.is_empty() && env.is_empty()
    ));
    Ok(())
}

#[test]
fn malformed_servers_are_refused() {
    let refused = |change: Value| parse_one(&change).err().unwrap_or_default();
    assert!(refused(json!({ "type": "mcp_server", "key": "pg" })).contains("`command`"));
    assert!(
        refused(json!({ "type": "mcp_server", "key": "pg", "command": "  " }))
            .contains("`command`")
    );
    assert!(refused(json!({ "type": "mcp_server", "command": "npx" })).contains("`key`"));
    assert!(
        refused(json!({ "type": "mcp_server", "key": "pg", "command": "npx", "args": "-y" }))
            .contains("list")
    );
    assert!(
        refused(json!({ "type": "mcp_server", "key": "pg", "command": "npx", "scope": "team" }))
            .contains("scope")
    );
    assert!(
        refused(json!({ "type": "mcp_server", "key": "pg", "command": "npx", "env": ["NOVALUE"] }))
            .contains("NAME=value")
    );
    assert!(
        refused(
            json!({ "type": "mcp_server", "key": "pg", "command": "npx", "env": [{ "name": "A" }] })
        )
        .contains("value")
    );
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    assert!(
        refused(json!({ "type": "mcp_server", "key": "pg", "command": long })).contains("longer")
    );
    assert!(
        refused(json!({ "type": "mcp_server", "key": "pg", "command": "npx", "args": [long] }))
            .contains("longer")
    );
}

#[test]
fn a_secret_value_from_the_agent_is_refused() {
    let error = parse_one(&json!({
        "type": "mcp_server",
        "key": "pg",
        "command": "npx",
        "env": [{ "name": "PGPASSWORD", "secret": true, "value": "hunter2" }],
    }))
    .err()
    .unwrap_or_default();
    assert!(error.contains("PGPASSWORD"));
    assert!(error.contains("Settings"));
    assert!(!error.contains("hunter2"));
}

fn propose_description(access: ToolAccess) -> String {
    tool_definitions_for(access)
        .as_array()
        .into_iter()
        .flatten()
        .find(|tool| tool.get("name") == Some(&json!("propose_changes")))
        .map_or_default(ToString::to_string)
}

#[test]
fn the_mcp_server_change_is_described_only_while_allowed() {
    let propose = ToolAccess {
        propose: true,
        ..ToolAccess::INSPECT
    };
    let with_mcp = ToolAccess {
        propose_mcp: true,
        ..propose
    };
    assert!(!propose_description(propose).contains("mcp_server"));
    assert!(propose_description(with_mcp).contains("mcp_server"));
    let off = server_instructions(propose);
    assert!(off.contains("MCP servers, environment variables"));
    assert!(!off.contains("mcp_server"));
    let on = server_instructions(with_mcp);
    assert!(on.contains("mcp_server"));
    assert!(on.contains("never send a secret's value"));
}

#[test]
fn the_mcp_group_needs_the_propose_group() {
    let with_mcp = ToolAccess {
        propose: true,
        propose_mcp: true,
        ..ToolAccess::INSPECT
    };
    assert_eq!(with_mcp.to_env(), "inspect,propose,propose_mcp");
    assert_eq!(ToolAccess::from_env(Some(&with_mcp.to_env())), with_mcp);
    let alone = ToolAccess::from_env(Some("inspect,propose_mcp"));
    assert!(!alone.propose_mcp);
    let not_proposing = ToolAccess {
        propose_mcp: true,
        ..ToolAccess::INSPECT
    };
    assert_eq!(not_proposing.to_env(), "inspect");
}
