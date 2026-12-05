use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use super::*;
use crate::{ApprovalMode, ProviderId};

#[test]
fn sends_text_before_embedded_usage() -> Result<(), Box<dyn std::error::Error>> {
    let params = json!({
        "sessionId": "chat-1",
        "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "Done." },
            "_meta": { "usage": { "inputTokens": 23, "outputTokens": 2 } }
        }
    });

    let usage = Arc::default();
    let (events, received) = async_channel::unbounded();
    handle_acp_notification(7, "chat-1", "session/update", &params, &usage, &events);
    assert!(matches!(
        received.try_recv()?,
        AgentEvent::TextDelta { local_id: 7, delta } if delta == "Done."
    ));
    assert!(matches!(
        received.try_recv()?,
        AgentEvent::UsageUpdated { local_id: 7, usage } if usage.total_tokens() == 25
    ));
    assert!(received.is_empty());
    Ok(())
}

/// Collects session events until `done` matches one, failing after a few seconds.
fn collect_until(
    events: &Receiver<AgentEvent>,
    done: impl Fn(&AgentEvent) -> bool,
) -> Result<Vec<AgentEvent>, Box<dyn std::error::Error>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        match events.try_recv() {
            Ok(event) => {
                let finished = done(&event);
                seen.push(event);
                if finished {
                    return Ok(seen);
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
    }
    Err(format!("timed out waiting for session event, saw {seen:?}").into())
}

#[cfg(unix)]
#[test]
fn turn_ends_after_its_last_update_and_idle_cancel_recovers()
-> Result<(), Box<dyn std::error::Error>> {
    // Fake agent: answers the prompt with one more update and then the result, then idles.
    let script = r#"IFS= read -r prompt || exit 1
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"last words"}}}}'
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"stopReason":"end_turn"}}'
IFS= read -r next"#;
    let dir = tempfile::tempdir()?;
    let (rpc, incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = SessionLaunchSpec {
        provider: ProviderId::Claude,
        binary: PathBuf::from("/bin/sh"),
        profile: None,
        cwd: dir.path().to_path_buf(),
        resume_remote_id: None,
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: false,
        oneshot_text: false,
        unattended: false,
        extra_env: Vec::new(),
    };
    let session = AcpSession {
        remote_id: String::from("s1"),
        supports_images: false,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming);

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(|| run_acp_event_loop(7, &spec, &session, &rpc, &mux, &event_tx));
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            cmd_tx.send_blocking(SessionCommand::SendPrompt {
                prompt: String::from("hi"),
                attachments: Vec::new(),
            })?;
            let turn = collect_until(&events, |event| {
                matches!(event, AgentEvent::TurnCompleted { .. })
            })?;
            let delta = turn
                .iter()
                .position(|event| matches!(event, AgentEvent::TextDelta { delta, .. } if delta == "last words"))
                .ok_or("missing final text delta")?;
            assert!(matches!(
                turn.last(),
                Some(AgentEvent::TurnCompleted { local_id: 7, stop_reason: Some(reason) })
                    if reason == "end_turn"
            ));
            assert!(delta < turn.len() - 1);

            // No prompt is in flight, so cancelling ends the turn locally instead of hanging.
            cmd_tx.send_blocking(SessionCommand::CancelTurn)?;
            let cancel = collect_until(&events, |event| {
                matches!(event, AgentEvent::TurnCompleted { .. })
            })?;
            assert!(matches!(
                cancel.as_slice(),
                [AgentEvent::TurnCompleted { local_id: 7, stop_reason: Some(reason) }]
                    if reason == "cancelled"
            ));
            Ok(())
        })();
        let _ = cmd_tx.send_blocking(SessionCommand::Close);
        result
    })
}
