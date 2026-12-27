//! Platform-independent tests of request dispatch, framing, and the bridge configuration.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::{
    BridgeConfig, MAX_IPC_REQUEST_BYTES, TokenStore, ToolHandler, decode_response, delegate_wait,
    dispatch_ipc_line, encode_request, encode_response, exceeds_limit, is_tool_call,
};
use crate::creso_mcp::delegation::TOOL_DELEGATE_TASK;
use crate::creso_mcp::model::CallerIdentity;
use crate::creso_mcp::protocol::ToolCallOutcome;
use crate::creso_mcp::{DELEGATE_TIMEOUT_MARGIN_SECS, TOOL_LIST_ACTIVE_AGENTS, ToolAccess};

fn caller(chat_id: &str, access: ToolAccess) -> CallerIdentity {
    CallerIdentity {
        chat_id: chat_id.to_owned(),
        project_root: PathBuf::from("/repo"),
        cwd: PathBuf::from("/repo"),
        access,
    }
}

fn echo_handler() -> ToolHandler {
    Arc::new(|caller, tool, arguments| {
        ToolCallOutcome::Ok(format!("{}:{tool}:{arguments}", caller.chat_id))
    })
}

fn request(token: &str, tool: &str) -> Result<String, Box<dyn Error>> {
    Ok(encode_request(token, tool, &json!({ "n": 1 })).ok_or("encode failed")?)
}

#[test]
fn dispatch_runs_an_allowed_tool_with_the_callers_identity() -> Result<(), Box<dyn Error>> {
    let tokens = TokenStore::new(true);
    let token = tokens.register(caller("claude-1", ToolAccess::INSPECT))?;
    let outcome = dispatch_ipc_line(
        &request(&token, TOOL_LIST_ACTIVE_AGENTS)?,
        &tokens,
        &echo_handler(),
    );
    assert_eq!(
        outcome,
        ToolCallOutcome::Ok(format!("claude-1:{TOOL_LIST_ACTIVE_AGENTS}:{{\"n\":1}}"))
    );
    Ok(())
}

#[test]
fn dispatch_refuses_tools_outside_the_allowlist() -> Result<(), Box<dyn Error>> {
    let tokens = TokenStore::new(true);
    let inspect = tokens.register(caller("claude-1", ToolAccess::INSPECT))?;
    let refused = dispatch_ipc_line(
        &request(&inspect, TOOL_DELEGATE_TASK)?,
        &tokens,
        &echo_handler(),
    );
    assert!(refused.is_error());
    assert!(refused.text().contains("not available"));

    let delegate_only = ToolAccess {
        inspect: false,
        delegate: true,
        propose: false,
        propose_mcp: false,
        live: false,
    };
    let delegate = tokens.register(caller("codex-1", delegate_only))?;
    let refused = dispatch_ipc_line(
        &request(&delegate, TOOL_LIST_ACTIVE_AGENTS)?,
        &tokens,
        &echo_handler(),
    );
    assert!(refused.text().contains("not available"));
    let allowed = dispatch_ipc_line(
        &request(&delegate, TOOL_DELEGATE_TASK)?,
        &tokens,
        &echo_handler(),
    );
    assert!(!allowed.is_error());
    Ok(())
}

#[test]
fn dispatch_rejects_unknown_revoked_replaced_and_disabled_tokens() -> Result<(), Box<dyn Error>> {
    let tokens = TokenStore::new(true);
    let handler = echo_handler();
    let unknown = dispatch_ipc_line(&request("0".repeat(64).as_str(), "x")?, &tokens, &handler);
    assert!(unknown.text().contains("Invalid or expired"));
    let empty = dispatch_ipc_line(&request("", TOOL_LIST_ACTIVE_AGENTS)?, &tokens, &handler);
    assert!(empty.text().contains("Invalid or expired"));

    let first = tokens.register(caller("claude-1", ToolAccess::INSPECT))?;
    let second = tokens.register(caller("claude-1", ToolAccess::INSPECT))?;
    let replaced = dispatch_ipc_line(
        &request(&first, TOOL_LIST_ACTIVE_AGENTS)?,
        &tokens,
        &handler,
    );
    assert!(replaced.text().contains("Invalid or expired"));

    tokens.revoke_chat(Path::new("/repo"), "claude-1");
    let revoked = dispatch_ipc_line(
        &request(&second, TOOL_LIST_ACTIVE_AGENTS)?,
        &tokens,
        &handler,
    );
    assert!(revoked.text().contains("Invalid or expired"));

    let third = tokens.register(caller("claude-2", ToolAccess::INSPECT))?;
    tokens.disable_and_clear();
    let disabled = dispatch_ipc_line(
        &request(&third, TOOL_LIST_ACTIVE_AGENTS)?,
        &tokens,
        &handler,
    );
    assert!(disabled.text().contains("disabled"));
    Ok(())
}

#[test]
fn dispatch_rejects_malformed_requests_without_calling_the_handler() {
    let tokens = TokenStore::new(true);
    let handler: ToolHandler = Arc::new(|_, _, _| ToolCallOutcome::Ok(String::from("called")));
    for line in [
        "",
        "not json",
        "{}",
        "{\"token\":1,\"tool\":\"x\",\"arguments\":{}}",
        "{\"token\":\"t\",\"arguments\":{}}",
        "[\"token\",\"tool\"]",
    ] {
        let outcome = dispatch_ipc_line(line, &tokens, &handler);
        assert_eq!(
            outcome,
            ToolCallOutcome::Err(String::from("Malformed IPC request.")),
            "{line}"
        );
    }
}

#[test]
fn request_and_response_lines_round_trip() -> Result<(), Box<dyn Error>> {
    let line = encode_request("tok", "get_doc", &json!({ "path": "a\nb" })).ok_or("encode")?;
    assert!(line.ends_with('\n'));
    assert_eq!(line.matches('\n').count(), 1, "one line per request");
    let parsed: Value = serde_json::from_str(&line)?;
    assert_eq!(parsed.get("token"), Some(&json!("tok")));
    assert_eq!(parsed.pointer("/arguments/path"), Some(&json!("a\nb")));

    for outcome in [
        ToolCallOutcome::Ok(String::from("line 1\nline 2")),
        ToolCallOutcome::Err(String::from("refused")),
    ] {
        let encoded = encode_response(&outcome).ok_or("encode")?;
        assert_eq!(encoded.matches('\n').count(), 1);
        assert_eq!(decode_response(&encoded), outcome);
    }
    assert!(
        decode_response("{\"ok\":true}")
            .text()
            .contains("invalid response")
    );
    assert!(decode_response("garbage").is_error());
    Ok(())
}

#[test]
fn size_limit_counts_bytes() {
    let limit = MAX_IPC_REQUEST_BYTES;
    let at_limit = "a".repeat(usize::try_from(limit).unwrap_or(usize::MAX));
    assert!(!exceeds_limit(&at_limit, limit));
    assert!(exceeds_limit(&format!("{at_limit}a"), limit));
    assert!(exceeds_limit("ää", 3));
}

#[test]
fn bridge_waits_for_delegations_beyond_their_time_limit() {
    let margin = DELEGATE_TIMEOUT_MARGIN_SECS;
    assert_eq!(
        delegate_wait(Some("120")),
        Duration::from_secs(120 + margin)
    );
    assert_eq!(
        delegate_wait(Some(" 30 ")),
        Duration::from_secs(30 + margin)
    );
    assert_eq!(
        delegate_wait(Some("x")),
        Duration::from_secs(15 * 60 + margin)
    );
    assert_eq!(delegate_wait(None), Duration::from_secs(15 * 60 + margin));
}

#[test]
fn only_tool_call_requests_run_on_their_own_thread() {
    assert!(is_tool_call(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}}"#
    ));
    assert!(!is_tool_call(r#"{"jsonrpc":"2.0","method":"tools/call"}"#));
    assert!(!is_tool_call(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#
    ));
    assert!(!is_tool_call("{not json"));
}

#[test]
fn unconfigured_bridge_answers_tool_calls_with_an_error() -> Result<(), Box<dyn Error>> {
    let bridge = BridgeConfig {
        socket: None,
        token: None,
        access: ToolAccess::INSPECT,
        delegate_wait: Duration::from_secs(1),
    };
    let line = json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": { "name": TOOL_LIST_ACTIVE_AGENTS, "arguments": {} },
    })
    .to_string();
    let reply = bridge.handle(&line).ok_or("no reply")?;
    assert_eq!(reply.get("id"), Some(&json!(7)));
    assert_eq!(reply.pointer("/result/isError"), Some(&json!(true)));
    let text = reply
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .ok_or("no text")?;
    assert!(text.contains("not configured"), "{text}");
    Ok(())
}
