use creso_agents::{McpCall, ToolCallInfo};

use super::super::mcp::{
    chat_label, describe_mcp_call, mcp_arguments_display, mcp_server_label, mcp_tool_label,
    shared_mcp_tool,
};

#[test]
fn server_labels_prefer_the_attached_name() {
    let known = [(String::from("acme_tickets"), String::from("Acme Tickets"))];
    assert_eq!(mcp_server_label("acme_tickets", &known), "Acme Tickets");
    assert_eq!(mcp_server_label("github", &known), "GitHub");
    assert_eq!(mcp_server_label("cresoedit", &[]), "CresoEdit");
    assert_eq!(mcp_server_label("my_server-two", &[]), "My server two");
    assert_eq!(mcp_server_label("", &[]), "");
}

#[test]
fn tool_labels_are_words() {
    assert_eq!(mcp_tool_label("list_issues"), "list issues");
    assert_eq!(mcp_tool_label("getPullRequest"), "get pull request");
    assert_eq!(
        mcp_tool_label("browser-take-screenshot"),
        "browser take screenshot"
    );
    assert_eq!(mcp_tool_label("get__state"), "get state");
    assert_eq!(mcp_tool_label("URL"), "URL");
}

#[test]
fn describe_names_server_and_tool() {
    let call = |server: &str, tool: &str| McpCall {
        server: server.to_owned(),
        tool: tool.to_owned(),
        arguments: None,
        result: None,
    };
    assert_eq!(
        describe_mcp_call(&call("github", "list_issues"), &[]),
        "GitHub · list issues"
    );
    assert_eq!(describe_mcp_call(&call("", "search"), &[]), "search");
    assert_eq!(describe_mcp_call(&call("", ""), &[]), "MCP tool");
}

#[test]
fn flat_arguments_are_key_value_lines() {
    assert_eq!(
        mcp_arguments_display(r#"{"limit":3,"open":true,"repo":"cresohq/cresoedit"}"#),
        "limit: 3\nopen: true\nrepo: cresohq/cresoedit"
    );
}

#[test]
fn nested_arguments_are_pretty_json_and_other_text_stays() {
    assert_eq!(
        mcp_arguments_display(r#"{"filter":{"state":"open"}}"#),
        "{\n  \"filter\": {\n    \"state\": \"open\"\n  }\n}"
    );
    assert_eq!(mcp_arguments_display("[1,2]"), "[\n  1,\n  2\n]");
    assert_eq!(
        mcp_arguments_display(r#"{"body":"cut off…"#),
        r#"{"body":"cut off…"#
    );
}

#[test]
fn group_names_the_tool_only_when_all_calls_share_it() {
    let call = |tool: &str| ToolCallInfo {
        mcp: Some(McpCall {
            server: String::from("github"),
            tool: tool.to_owned(),
            arguments: None,
            result: None,
        }),
        ..ToolCallInfo::default()
    };
    let same = [call("get_issue"), call("get_issue"), call("get_issue")];
    assert_eq!(
        shared_mcp_tool(&same).map(|mcp| mcp.tool.as_str()),
        Some("get_issue")
    );
    let mixed = [call("get_issue"), call("list_issues")];
    assert!(shared_mcp_tool(&mixed).is_none());
    let with_builtin = [call("get_issue"), ToolCallInfo::default()];
    assert!(shared_mcp_tool(&with_builtin).is_none());
    assert!(shared_mcp_tool(&Vec::<ToolCallInfo>::new()).is_none());
}

#[test]
fn chats_name_their_servers_and_say_when_they_changed() {
    let labels = [String::from("Notes"), String::from("Stars")];
    assert_eq!(chat_label(&[], false), None);
    assert_eq!(
        chat_label(&labels, false).as_deref(),
        Some("MCP: Notes, Stars")
    );
    assert!(
        chat_label(&labels, true)
            .is_some_and(|text| text.starts_with("MCP: Notes, Stars") && text.contains("changed"))
    );
    assert!(chat_label(&[], true).is_some_and(|text| text.contains("changed")));
}
