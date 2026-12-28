//! Restoring a chat on a fake agent: requests and exits before and after the `session/load`
//! answer.

use std::path::Path;
use std::thread;

use super::{CloseOnDrop, collect_until, fake_agent_spec};
use crate::protocol::acp::session::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const INIT_REPLY: &str = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r load || exit 1
"#;

const REPLAY: &str = r#"printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"replayed"}}}}'
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"session_info_update","title":"Restored title"}}}'
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"Compact"}]}}}'
"#;

const PERMISSION_REQUEST: &str = r#"printf '%s\n' '{"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"toolCallId":"t1","title":"Run ls"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]}}'
"#;

const LOAD_REPLY: &str = r#"printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{}}'
"#;

/// Restores chat `s1` on a fake agent that runs `script` after answering `initialize` and reading
/// `session/load`, and hands the session's command sender and events to `test`.
fn restore_on_fake_agent<T>(
    script: &str,
    dir: &Path,
    test: impl FnOnce(&Sender<SessionCommand>, &Receiver<AgentEvent>) -> TestResult<T>,
) -> TestResult<T> {
    let script = format!("{INIT_REPLY}{script}");
    let (rpc, incoming) = JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", &script], dir, &[])?;
    let spec = SessionLaunchSpec {
        resume_remote_id: Some(String::from("s1")),
        ..fake_agent_spec(dir)
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    thread::scope(|scope| {
        scope.spawn(|| serve_acp_session(7, &spec, &rpc, incoming, (&cmd_rx, None), &event_tx));
        let result = {
            let _close = CloseOnDrop(&cmd_tx);
            test(&cmd_tx, &events)
        };
        rpc.shutdown();
        result
    })
}

fn answer_permission(cmd_tx: &Sender<SessionCommand>, seen: &[AgentEvent]) -> TestResult {
    let Some(AgentEvent::PermissionRequested { request, .. }) = seen.last() else {
        return Err("missing permission request".into());
    };
    cmd_tx.send_blocking(SessionCommand::RespondPermission {
        request_id: request.request_id.clone(),
        option_id: String::from("allow"),
    })?;
    Ok(())
}

fn read_json(path: &Path) -> TestResult<Value> {
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

fn assert_allowed_request_9(dir: &Path) -> TestResult {
    let answer = read_json(&dir.join("answer.json"))?;
    assert_eq!(answer.get("id"), Some(&json!(9)));
    assert_eq!(
        answer.pointer("/result/outcome/optionId"),
        Some(&json!("allow"))
    );
    Ok(())
}

/// Title and slash commands from the replay reach the chat; replayed messages do not.
fn assert_replay_details(seen: &[AgentEvent]) {
    assert!(seen.iter().any(|event| matches!(
        event,
        AgentEvent::TitleUpdated { title, .. } if title == "Restored title"
    )));
    assert!(seen.iter().any(|event| matches!(
        event,
        AgentEvent::CommandsUpdated { commands, .. } if commands.len() == 1
    )));
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, AgentEvent::TextDelta { .. }))
    );
}

#[cfg(unix)]
#[test]
fn permission_asked_before_the_load_answer_reaches_the_user() -> TestResult {
    // The agent waits for the permission answer before it answers the load.
    let script = format!(
        r#"{REPLAY}{PERMISSION_REQUEST}IFS= read -r answer || exit 1
printf '%s\n' "$answer" > answer.json
{LOAD_REPLY}IFS= read -r prompt || exit 1
printf '%s\n' "$prompt" >> prompts.jsonl
printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
while IFS= read -r more; do printf '%s\n' "$more" >> prompts.jsonl; done"#
    );
    let dir = tempfile::tempdir()?;
    restore_on_fake_agent(&script, dir.path(), |cmd_tx, events| {
        let asked = collect_until(events, |event| {
            matches!(event, AgentEvent::PermissionRequested { .. })
        })?;
        assert!(
            !asked
                .iter()
                .any(|event| matches!(event, AgentEvent::Connected { .. }))
        );
        answer_permission(cmd_tx, &asked)?;
        // Typed while the chat still loads: sent once the session is open, and only once.
        cmd_tx.send_blocking(SessionCommand::SendPrompt {
            prompt: String::from("queued while loading"),
            attachments: Vec::new(),
        })?;
        let turn = collect_until(events, |event| {
            matches!(event, AgentEvent::TurnCompleted { .. })
        })?;
        assert!(matches!(
            turn.first(),
            Some(AgentEvent::Connected {
                resume_failed: None,
                ..
            })
        ));
        assert_replay_details(&turn);
        assert!(matches!(
            turn.last(),
            Some(AgentEvent::TurnCompleted { stop_reason: Some(reason), .. }) if reason == "end_turn"
        ));
        assert_allowed_request_9(dir.path())?;
        let prompts = std::fs::read_to_string(dir.path().join("prompts.jsonl"))?;
        assert_eq!(prompts.matches("queued while loading").count(), 1);
        assert!(prompts.contains(r#""method":"session/prompt""#));
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn permission_asked_after_the_load_answer_reaches_the_user() -> TestResult {
    let script = format!(
        r#"{REPLAY}{LOAD_REPLY}{PERMISSION_REQUEST}IFS= read -r answer || exit 1
printf '%s\n' "$answer" > answer.json"#
    );
    let dir = tempfile::tempdir()?;
    restore_on_fake_agent(&script, dir.path(), |cmd_tx, events| {
        let asked = collect_until(events, |event| {
            matches!(event, AgentEvent::PermissionRequested { .. })
        })?;
        assert!(matches!(
            asked.first(),
            Some(AgentEvent::Connected {
                resume_failed: None,
                ..
            })
        ));
        assert_replay_details(&asked);
        answer_permission(cmd_tx, &asked)?;
        collect_until(events, |event| matches!(event, AgentEvent::Exited { .. }))?;
        assert_allowed_request_9(dir.path())
    })
}

#[cfg(unix)]
#[test]
fn agent_exit_before_the_load_answer_shows_its_status_and_stderr() -> TestResult {
    let script = r"printf '%s\n' 'QA restore failure 731' >&2
exit 42";
    let dir = tempfile::tempdir()?;
    restore_on_fake_agent(script, dir.path(), |_, events| {
        let seen = collect_until(events, |event| matches!(event, AgentEvent::Exited { .. }))?;
        assert!(matches!(
            seen.as_slice(),
            [
                AgentEvent::Error { local_id: 7, message },
                AgentEvent::Exited { local_id: 7, exit_code: Some(42) },
            ] if message == "Claude Code exited while restoring the chat (exit code 42)\nQA restore failure 731"
        ));
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn agent_exit_after_the_load_answer_shows_its_stderr() -> TestResult {
    let script = format!(
        r"{REPLAY}{LOAD_REPLY}printf '%s\n' 'panic: replay' >&2
exit 3"
    );
    let dir = tempfile::tempdir()?;
    restore_on_fake_agent(&script, dir.path(), |_, events| {
        let seen = collect_until(events, |event| matches!(event, AgentEvent::Exited { .. }))?;
        assert!(matches!(seen.first(), Some(AgentEvent::Connected { .. })));
        assert_replay_details(&seen);
        assert!(matches!(
            seen.get(seen.len().saturating_sub(2)..),
            Some([
                AgentEvent::Error { message, .. },
                AgentEvent::Exited { exit_code: Some(3), .. },
            ]) if message == "panic: replay"
        ));
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn permission_still_open_when_the_load_answers_is_shown_again_after_connecting() -> TestResult {
    // The agent asks and answers the load without waiting for the decision.
    let script = format!(
        r#"{REPLAY}{PERMISSION_REQUEST}{LOAD_REPLY}IFS= read -r answer || exit 1
printf '%s\n' "$answer" > answer.json"#
    );
    let dir = tempfile::tempdir()?;
    restore_on_fake_agent(&script, dir.path(), |cmd_tx, events| {
        let connected = collect_until(events, |event| {
            matches!(event, AgentEvent::Connected { .. })
        })?;
        assert!(matches!(
            connected.as_slice(),
            [
                AgentEvent::PermissionRequested { .. },
                AgentEvent::Connected { .. }
            ]
        ));
        // Shown again after `Connected`, which counts the chat as idle.
        let asked = collect_until(events, |event| {
            matches!(event, AgentEvent::PermissionRequested { .. })
        })?;
        assert_replay_details(&asked);
        answer_permission(cmd_tx, &asked)?;
        collect_until(events, |event| matches!(event, AgentEvent::Exited { .. }))?;
        assert_allowed_request_9(dir.path())
    })
}

#[cfg(unix)]
#[test]
fn agent_exit_after_refusing_the_load_shows_its_status_not_a_broken_pipe() -> TestResult {
    let script = r#"printf '%s\n' 'QA restore failure 731' >&2
printf '%s\n' '{"jsonrpc":"2.0","id":2,"error":{"code":-32002,"message":"Session not found"}}'
exit 42"#;
    let dir = tempfile::tempdir()?;
    restore_on_fake_agent(script, dir.path(), |_, events| {
        let seen = collect_until(events, |event| matches!(event, AgentEvent::Exited { .. }))?;
        assert!(matches!(
            seen.as_slice(),
            [
                AgentEvent::Error { local_id: 7, message },
                AgentEvent::Exited { local_id: 7, exit_code: Some(42) },
            ] if message == "Claude Code exited while restoring the chat (exit code 42)\nQA restore failure 731"
        ));
        Ok(())
    })
}
