use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::thread;
#[cfg(unix)]
use std::time::{Duration, Instant};

use super::*;
use crate::{ApprovalMode, ProviderId};

// These tests run fake agents as /bin/sh scripts.
#[cfg(unix)]
mod claude_mode;
#[cfg(unix)]
mod grok_tasks;
mod read_only;
#[cfg(unix)]
mod restore;

#[test]
fn usage_updates_maintain_session_cost_and_context() -> Result<(), Box<dyn std::error::Error>> {
    let mut state = AcpEventLoopState::default();
    let (events, received) = async_channel::unbounded();
    for (used, cost) in [
        (42, json!({"amount": 0.125, "currency": "USD"})),
        (47, Value::Null),
    ] {
        let params = json!({
            "sessionId": "s1",
            "update": {"sessionUpdate": "usage_update", "used": used, "size": 200_000, "cost": cost},
        });
        handle_acp_notification(7, "s1", "session/update", &params, &mut state, &events);
        let AgentEvent::UsageUpdated { usage, .. } = received.try_recv()? else {
            return Err("missing usage update".into());
        };
        assert_eq!(usage.total_tokens(), used);
        assert_eq!(
            usage.cost,
            Some(crate::UsageCost {
                amount: 0.125,
                currency: String::from("USD")
            })
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn routine_applies_saved_model_variant_before_connecting() -> Result<(), Box<dyn std::error::Error>>
{
    // Antigravity accepts the combined ID from availableModels and returns two chat controls.
    let script = r#"IFS= read -r init || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
IFS= read -r new || exit 1
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","models":{"availableModels":[{"modelId":"neon-high"},{"modelId":"hydrogen-medium"}]},"configOptions":[{"id":"model","currentValue":"neon","options":[{"value":"neon"},{"value":"hydrogen"}]},{"id":"thought_level","currentValue":"high"}]}}'
IFS= read -r set || exit 1
case "$set" in *'"value":"hydrogen-medium"'*) ;; *) exit 1 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"configOptions":[{"id":"model","currentValue":"hydrogen"},{"id":"thought_level","currentValue":"medium"}]}}'
IFS= read -r rest"#;
    let dir = tempfile::tempdir()?;
    let (rpc, _incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let spec = SessionLaunchSpec {
        provider: ProviderId::Antigravity,
        initial_model: Some(String::from("hydrogen-medium")),
        access: crate::SessionAccess::Unattended,
        ..fake_agent_spec(dir.path())
    };
    let (_tx, inputs) = std::sync::mpsc::channel();
    let (events, received) = async_channel::unbounded();
    let result = initialize_acp_session(7, &spec, &rpc, (&inputs, None), &events);
    rpc.shutdown();
    assert!(result.is_ok());
    let AgentEvent::Connected { config_options, .. } = received.try_recv()? else {
        return Err("missing connection event".into());
    };
    assert!(matches!(config_options.as_slice(), [model, level]
        if model.current_value == "hydrogen" && level.current_value == "medium"));
    Ok(())
}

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
        access: crate::SessionAccess::Interactive,
        extra_env: vec![(
            String::from(crate::quota::DISABLE_QUOTA_PROBE_ENV),
            String::from("1"),
        )],
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
    }
}

/// Collects session events until `done` matches one, failing after a few seconds.
#[cfg(unix)]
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
        claude_mode: None,
        first_message_context: None,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming)?;

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(move || {
            run_acp_event_loop(
                7,
                &spec,
                &session,
                &rpc,
                (LoadReplay::default(), None),
                &mux,
                &event_tx,
            );
        });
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
        claude_mode: None,
        first_message_context: None,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming)?;

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(move || {
            run_acp_event_loop(
                7,
                &spec,
                &session,
                &rpc,
                (LoadReplay::default(), None),
                &mux,
                &event_tx,
            );
        });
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
        claude_mode: None,
        first_message_context: None,
    };
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, events) = async_channel::unbounded();
    let mux = multiplex_session_input("acp-test", 7, &cmd_rx, incoming)?;
    let steer = |prompt_id: u64, prompt: &str| SessionCommand::SteerPrompt {
        prompt_id,
        prompt: prompt.to_owned(),
        attachments: Vec::new(),
    };
    let steer_finished = |event: &AgentEvent| matches!(event, AgentEvent::SteerFinished { .. });

    thread::scope(|scope| -> Result<(), Box<dyn std::error::Error>> {
        scope.spawn(move || {
            run_acp_event_loop(
                7,
                &spec,
                &session,
                &rpc,
                (LoadReplay::default(), None),
                &mux,
                &event_tx,
            );
        });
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
