#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::sync::mpsc;

#[cfg(unix)]
use serde_json::json;

use super::*;

#[cfg(unix)]
fn update(params: Value) -> SessionInput {
    SessionInput::Rpc(IncomingRpc::Notification {
        method: String::from("session/update"),
        params,
        at: 0,
    })
}

fn stderr(line: &str) -> SessionInput {
    SessionInput::Rpc(IncomingRpc::StderrLine(line.to_owned()))
}

/// An idle process the load context can answer requests to.
#[cfg(unix)]
fn idle_rpc(dir: &Path) -> Result<JsonRpcProcess, Box<dyn std::error::Error>> {
    let (rpc, _incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", "cat >/dev/null"], dir, &[])?;
    Ok(rpc)
}

#[cfg(unix)]
#[test]
fn load_keeps_title_and_commands_and_hands_the_rest_on() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let rpc = idle_rpc(dir.path())?;
    let (inputs_tx, inputs) = mpsc::channel();
    let (event_tx, events) = async_channel::unbounded();
    let ctx = LoadContext {
        local_id: 7,
        rpc: &rpc,
        inputs: &inputs,
        event_tx: &event_tx,
    };
    for input in [
        update(json!({
            "sessionId": "chat-1",
            "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Replayed" } }
        })),
        update(json!({
            "sessionId": "chat-1",
            "update": { "sessionUpdate": "session_info_update", "title": " Fix parser " }
        })),
        update(json!({
            "sessionId": "chat-1",
            "update": {
                "sessionUpdate": "available_commands_update",
                "availableCommands": [{ "name": "compact", "description": "Compact" }]
            }
        })),
        stderr("warming up"),
        SessionInput::Command(SessionCommand::SendPrompt {
            prompt: String::from("queued"),
            attachments: Vec::new(),
        }),
        SessionInput::Rpc(IncomingRpc::Response {
            id: 2,
            outcome: Ok(json!({ "configOptions": [] })),
        }),
    ] {
        inputs_tx.send(input)?;
    }

    let (end, replay) = wait_for_load(&ctx, "chat-1", Some(2), Duration::from_secs(5));
    rpc.shutdown();
    assert!(matches!(end, LoadEnd::Loaded(result) if result == json!({ "configOptions": [] })));
    assert_eq!(replay.title.as_deref(), Some("Fix parser"));
    assert_eq!(
        replay.commands.as_deref().map(<[AgentCommand]>::len),
        Some(1)
    );
    assert!(matches!(
        replay.backlog.as_slice(),
        [
            SessionInput::Rpc(IncomingRpc::StderrLine(line)),
            SessionInput::Command(SessionCommand::SendPrompt { prompt, .. }),
        ] if line == "warming up" && prompt == "queued"
    ));
    assert!(events.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn load_ends_at_exit_close_or_timeout() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let rpc = idle_rpc(dir.path())?;
    let (inputs_tx, inputs) = mpsc::channel();
    let (event_tx, _events) = async_channel::unbounded();
    let ctx = LoadContext {
        local_id: 7,
        rpc: &rpc,
        inputs: &inputs,
        event_tx: &event_tx,
    };
    let timeout = Duration::from_millis(20);

    inputs_tx.send(stderr("QA restore failure 731"))?;
    inputs_tx.send(SessionInput::Rpc(IncomingRpc::Exited(Some(42))))?;
    let (end, replay) = wait_for_load(&ctx, "chat-1", Some(2), timeout);
    assert!(matches!(end, LoadEnd::Exited(Some(42))));
    assert_eq!(
        load_exit_message(ProviderId::Claude, Some(42), &replay.backlog),
        "Claude Code exited while restoring the chat (exit code 42)\nQA restore failure 731"
    );

    // A response to another request does not end the load; the timeout does.
    inputs_tx.send(SessionInput::Rpc(IncomingRpc::Response {
        id: 5,
        outcome: Ok(Value::Null),
    }))?;
    let (end, replay) = wait_for_load(&ctx, "chat-1", Some(2), timeout);
    assert!(
        matches!(end, LoadEnd::Failed(AgentError::Timeout(method)) if method == "session/load")
    );
    assert_eq!(replay.backlog.len(), 1);

    inputs_tx.send(SessionInput::Command(SessionCommand::Close))?;
    assert!(matches!(
        wait_for_load(&ctx, "chat-1", Some(2), timeout).0,
        LoadEnd::Closed
    ));

    inputs_tx.send(SessionInput::Rpc(IncomingRpc::Response {
        id: 2,
        outcome: Err(String::from("[-32002] Session not found")),
    }))?;
    assert!(matches!(
        wait_for_load(&ctx, "chat-1", Some(2), timeout).0,
        LoadEnd::Failed(AgentError::Protocol(message)) if message.contains("Session not found")
    ));
    rpc.shutdown();
    Ok(())
}

#[test]
fn exit_message_shows_only_a_safe_stderr_tail() {
    let mut backlog: Vec<SessionInput> = (0..20).map(|n| stderr(&format!("line {n}"))).collect();
    backlog.push(stderr("   "));
    backlog.push(stderr("\u{1b}[31mred\u{1b}[0m alert\u{7}\r"));
    backlog.push(stderr(&"x".repeat(STDERR_LINE_MAX_CHARS + 10)));
    let message = load_exit_message(ProviderId::Claude, None, &backlog);
    let lines: Vec<&str> = message.lines().collect();
    assert_eq!(
        lines.first(),
        Some(&"Claude Code exited while restoring the chat")
    );
    assert_eq!(lines.len(), STDERR_TAIL_LINES + 1);
    assert_eq!(lines.get(1), Some(&"line 10"));
    assert_eq!(lines.get(STDERR_TAIL_LINES - 1), Some(&"red alert"));
    let long = lines.last().copied().unwrap_or_default();
    assert_eq!(long.chars().count(), STDERR_LINE_MAX_CHARS + 1);
    assert!(long.ends_with('…'));
}
