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

    let mut state = AcpEventLoopState::default();
    let (events, received) = async_channel::unbounded();
    handle_acp_notification(7, "chat-1", "session/update", &params, &mut state, &events);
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

/// Launch spec for a fake Claude agent run by `/bin/sh` in `cwd`.
fn fake_agent_spec(cwd: &Path) -> SessionLaunchSpec {
    SessionLaunchSpec {
        provider: ProviderId::Claude,
        binary: PathBuf::from("/bin/sh"),
        profile: None,
        cwd: cwd.to_path_buf(),
        resume_remote_id: None,
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: false,
        oneshot_text: false,
        unattended: false,
        extra_env: vec![(
            String::from(crate::quota::DISABLE_QUOTA_PROBE_ENV),
            String::from("1"),
        )],
        restore_cwd: None,
    }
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
    let spec = fake_agent_spec(dir.path());
    let session = AcpSession {
        remote_id: String::from("s1"),
        supports_images: false,
        supports_steering: false,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming);

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(|| run_acp_event_loop(7, &spec, &session, &rpc, Vec::new(), &mux, &event_tx));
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

#[cfg(unix)]
#[test]
fn agent_started_turn_streams_and_stop_interrupts_it() -> Result<(), Box<dyn std::error::Error>> {
    // Fake agent: the prompt schedules a wake-up and ends; the wake-up turn starts on its own,
    // then waits for our stop of its task.
    let script = r#"IFS= read -r prompt || exit 1
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","toolCallId":"w1","name":"ScheduleWakeup","status":"completed","rawInput":{"delaySeconds":300,"reason":"check CI"}}}}'
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"stopReason":"end_turn"}}'
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"async_task_spawned","asyncTaskId":"autonomous-turn-1","name":"Claude is working","taskType":"turn","description":"A scheduled wakeup fired.","showInTranscript":false,"canStop":true}}}'
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"woke up"}}}}'
IFS= read -r stop || exit 1
case "$stop" in *_session/async_task/stop*autonomous-turn-1*) ;; *) exit 3 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"async_task_state_update","asyncTaskId":"autonomous-turn-1","state":"stopped"}}}'
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{}}'
IFS= read -r next"#;
    let dir = tempfile::tempdir()?;
    let (rpc, incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = fake_agent_spec(dir.path());
    let session = AcpSession {
        remote_id: String::from("s1"),
        supports_images: false,
        supports_steering: false,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming);

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(|| run_acp_event_loop(7, &spec, &session, &rpc, Vec::new(), &mux, &event_tx));
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            cmd_tx.send_blocking(SessionCommand::SendPrompt {
                prompt: String::from("loop"),
                attachments: Vec::new(),
            })?;
            let turn = collect_until(&events, |event| {
                matches!(event, AgentEvent::TurnCompleted { .. })
            })?;
            let tool = turn
                .iter()
                .position(|event| matches!(event, AgentEvent::ToolCallUpdated { tool_call, .. } if tool_call.name == "Schedule wake-up"))
                .ok_or("missing wake-up tool call")?;
            assert!(matches!(
                turn.get(tool + 1),
                Some(AgentEvent::WakeupChanged { change: crate::WakeupChange::Scheduled(wakeup), .. })
                    if wakeup.reason == "check CI"
            ));

            let woke = collect_until(
                &events,
                |event| matches!(event, AgentEvent::TextDelta { delta, .. } if delta == "woke up"),
            )?;
            assert!(matches!(
                woke.first(),
                Some(AgentEvent::AutonomousTurnStarted {
                    local_id: 7,
                    cause: crate::AutonomousTurnCause::ScheduledWakeup
                })
            ));

            cmd_tx.send_blocking(SessionCommand::CancelTurn)?;
            let stopped = collect_until(&events, |event| {
                matches!(event, AgentEvent::TurnCompleted { .. })
            })?;
            assert!(matches!(
                stopped.as_slice(),
                [AgentEvent::TurnCompleted { local_id: 7, stop_reason: Some(reason) }]
                    if reason == "cancelled"
            ));
            Ok(())
        })();
        let _ = cmd_tx.send_blocking(SessionCommand::Close);
        result
    })
}

#[cfg(unix)]
#[test]
fn steers_into_the_running_turn_and_requeues_after_it_ended()
-> Result<(), Box<dyn std::error::Error>> {
    // Fake agent: takes the first steer while the prompt runs, then ends the turn and answers
    // the second steer with `promptRequired`.
    let script = r#"IFS= read -r prompt || exit 1
IFS= read -r steer || exit 1
for part in _session/steering promptRequired 'Use v2'; do
  case "$steer" in *"$part"*) ;; *) exit 3 ;; esac
done
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"outcome":"injected"}}'
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"stopReason":"end_turn"}}'
IFS= read -r late || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"outcome":"promptRequired","reason":"noRunningTurn"}}'
IFS= read -r next"#;
    let dir = tempfile::tempdir()?;
    let (rpc, incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = fake_agent_spec(dir.path());
    let session = AcpSession {
        remote_id: String::from("s1"),
        supports_images: false,
        supports_steering: true,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming);
    let steer = |prompt_id: u64, prompt: &str| SessionCommand::SteerPrompt {
        prompt_id,
        prompt: prompt.to_owned(),
        attachments: Vec::new(),
    };
    let steer_finished = |event: &AgentEvent| matches!(event, AgentEvent::SteerFinished { .. });

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(|| run_acp_event_loop(7, &spec, &session, &rpc, Vec::new(), &mux, &event_tx));
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            cmd_tx.send_blocking(SessionCommand::SendPrompt {
                prompt: String::from("hi"),
                attachments: Vec::new(),
            })?;
            cmd_tx.send_blocking(steer(5, "Use v2"))?;
            let injected = collect_until(&events, steer_finished)?;
            assert!(matches!(
                injected.last(),
                Some(AgentEvent::SteerFinished {
                    local_id: 7,
                    prompt_id: 5,
                    outcome: SteerOutcome::Injected
                })
            ));
            collect_until(&events, |event| {
                matches!(event, AgentEvent::TurnCompleted { .. })
            })?;

            cmd_tx.send_blocking(steer(6, "Too late"))?;
            let late = collect_until(&events, steer_finished)?;
            assert!(matches!(
                late.as_slice(),
                [AgentEvent::SteerFinished {
                    local_id: 7,
                    prompt_id: 6,
                    outcome: SteerOutcome::Requeue
                }]
            ));
            Ok(())
        })();
        let _ = cmd_tx.send_blocking(SessionCommand::Close);
        result
    })
}

#[test]
fn sends_markdown_only_prompts_unchanged() -> Result<(), Box<dyn std::error::Error>> {
    for prompt in ["1.", "-", "#", "---", "```"] {
        let content = acp_prompt_content(prompt, &[], false)?;
        assert_eq!(content, vec![json!({ "type": "text", "text": prompt })]);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn restored_chat_answers_a_permission_request_sent_during_replay()
-> Result<(), Box<dyn std::error::Error>> {
    // Fake agent: asks for permission while replaying the loaded chat, then records the answer.
    let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r load || exit 1
printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"replayed"}}}}'
printf '%s\n' '{"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"toolCallId":"t1","title":"Run ls"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"}]}}'
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{}}'
IFS= read -r answer || exit 1
printf '%s\n' "$answer" > answer.json"#;
    let dir = tempfile::tempdir()?;
    let (rpc, incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = SessionLaunchSpec {
        resume_remote_id: Some(String::from("s1")),
        ..fake_agent_spec(dir.path())
    };
    let (event_tx, events) = async_channel::unbounded();
    let (session, replayed) = initialize_acp_session(7, &spec, &rpc, &incoming, &event_tx)
        .ok_or("restoring the chat failed")?;
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming);

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(|| run_acp_event_loop(7, &spec, &session, &rpc, replayed, &mux, &event_tx));
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let seen = collect_until(&events, |event| {
                matches!(event, AgentEvent::PermissionRequested { .. })
            })?;
            assert!(matches!(
                seen.first(),
                Some(AgentEvent::Connected {
                    resume_failed: None,
                    ..
                })
            ));
            assert!(
                !seen
                    .iter()
                    .any(|event| matches!(event, AgentEvent::TextDelta { .. }))
            );
            let Some(AgentEvent::PermissionRequested { request, .. }) = seen.last() else {
                return Err("missing permission request".into());
            };
            cmd_tx.send_blocking(SessionCommand::RespondPermission {
                request_id: request.request_id.clone(),
                option_id: String::from("allow"),
            })?;
            collect_until(&events, |event| matches!(event, AgentEvent::Exited { .. }))?;
            let answer: Value =
                serde_json::from_str(&std::fs::read_to_string(dir.path().join("answer.json"))?)?;
            assert_eq!(answer.get("id"), Some(&json!(9)));
            assert_eq!(
                answer.pointer("/result/outcome/optionId"),
                Some(&json!("allow"))
            );
            Ok(())
        })();
        let _ = cmd_tx.send_blocking(SessionCommand::Close);
        result
    })
}

#[cfg(unix)]
#[test]
fn agent_exit_while_restoring_a_chat_fails_the_load() -> Result<(), Box<dyn std::error::Error>> {
    let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r load || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{}}'
IFS= read -r next"#;
    let dir = tempfile::tempdir()?;
    let (rpc, _agent_frames) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = SessionLaunchSpec {
        resume_remote_id: Some(String::from("s1")),
        ..fake_agent_spec(dir.path())
    };
    // The agent's frames as the drain sees them: it crashed right after answering the load.
    let (frames_tx, frames) = async_channel::unbounded();
    frames_tx.try_send(IncomingRpc::StderrLine(String::from("panic: replay")))?;
    frames_tx.try_send(IncomingRpc::Exited(Some(3)))?;
    let (event_tx, events) = async_channel::unbounded();

    let session = initialize_acp_session(7, &spec, &rpc, &frames, &event_tx);
    rpc.shutdown();
    assert!(session.is_none());
    assert!(matches!(
        events.try_recv()?,
        AgentEvent::Error { local_id: 7, message }
            if message == "Claude Code exited while restoring the chat (exit code 3)\npanic: replay"
    ));
    assert!(events.is_empty());
    Ok(())
}
