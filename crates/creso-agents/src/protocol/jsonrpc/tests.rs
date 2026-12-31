use std::io::Read as _;

use super::*;

fn pending_call(pending: &PendingMap, id: u64, method: &str) -> Result<PendingCall, AgentError> {
    let (sender, receiver) = mpsc::sync_channel(1);
    pending
        .lock()
        .map_err(|_| AgentError::Protocol("test pending lock poisoned".into()))?
        .insert(id, Waiter::Blocking(sender));
    Ok(PendingCall {
        id,
        method: method.into(),
        receiver,
        pending: Arc::clone(pending),
    })
}

#[test]
fn buffers_split_frames_and_skips_malformed_or_truncated_lines() -> Result<(), AgentError> {
    let pending = PendingMap::default();
    let call = pending_call(&pending, 7, "status")?;
    let (tx, rx) = async_channel::unbounded();
    let first = b"\nstartup log\n{\"id\":7,\n{\"method\":\"up".as_slice();
    let second = concat!(
        "date\",\"params\":{\"text\":\"one\\ntwo\"}}\r\n",
        "{\"method\":\"approve\",\"id\":\"server-1\"}\n",
        "{\"id\":7,\"result\":\"ready\"}\n",
        "{\"method\":\"truncated",
    );
    read_stdout_loop(first.chain(second.as_bytes()), &pending, &tx);

    assert!(matches!(
        rx.try_recv(),
        Ok(IncomingRpc::Notification { method, params, .. })
            if method == "update" && params == json!({"text": "one\ntwo"})
    ));
    assert!(matches!(
        rx.try_recv(),
        Ok(IncomingRpc::ServerRequest { method, id, params })
            if method == "approve" && id == "server-1" && params.is_null()
    ));
    assert!(rx.is_empty());
    assert_eq!(call.wait(Duration::ZERO)?, (json!("ready"), 6));
    Ok(())
}

#[test]
fn keeps_reading_frames_after_a_non_utf8_line() -> Result<(), AgentError> {
    let pending = PendingMap::default();
    let call = pending_call(&pending, 1, "initialize")?;
    let (tx, rx) = async_channel::unbounded();
    let frames = b"\xff\n{\"id\":1,\"result\":{\"protocolVersion\":1}}\n".as_slice();
    read_stdout_loop(frames, &pending, &tx);

    assert_eq!(call.wait(Duration::ZERO)?.0, json!({"protocolVersion": 1}));
    assert!(rx.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn agent_printing_invalid_utf8_still_answers_initialize() -> Result<(), Box<dyn std::error::Error>>
{
    // Fake agent: one byte that is not UTF-8 on stdout and stderr, then the initialize answer.
    let script = r#"IFS= read -r request || exit 1
printf '\377\n'
printf 'warn \377\n' >&2
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
printf 'after\n' >&2"#;
    let dir = tempfile::tempdir()?;
    let (process, incoming) =
        JsonRpcProcess::spawn(Path::new("/bin/sh"), &["-c", script], dir.path(), &[])?;
    let result = process.call("initialize", &json!({}), Duration::from_secs(5))?;
    assert_eq!(result, json!({"protocolVersion": 1}));

    // The stream closes once both reader threads have finished.
    let mut stderr = Vec::new();
    while let Ok(message) = incoming.recv_blocking() {
        if let IncomingRpc::StderrLine(line) = message {
            stderr.push(line);
        }
    }
    assert_eq!(stderr, ["warn \u{fffd}", "after"]);
    Ok(())
}

#[test]
fn correlates_out_of_order_responses_and_delivers_rpc_errors() -> Result<(), AgentError> {
    let pending = PendingMap::default();
    let first = pending_call(&pending, 1, "first")?;
    let second = pending_call(&pending, 2, "second")?;
    let (tx, rx) = async_channel::unbounded();
    let frames = concat!(
        "{\"id\":\"2\",\"error\":{\"code\":-32601,\"message\":\"method not found\"}}\n",
        "{\"id\":99,\"result\":\"unrelated\"}\n",
        "{\"id\":2,\"result\":\"duplicate\"}\n",
        "{\"id\":1,\"result\":{\"ok\":true}}\n",
    );
    read_stdout_loop(frames.as_bytes(), &pending, &tx);

    assert_eq!(first.wait(Duration::ZERO)?.0, json!({"ok": true}));
    assert!(matches!(
        second.wait(Duration::ZERO),
        Err(AgentError::Protocol(message)) if message == "[-32601] method not found"
    ));
    assert!(rx.is_empty());
    Ok(())
}

#[test]
fn queues_ordered_responses_behind_earlier_notifications() -> Result<(), AgentError> {
    let pending = PendingMap::default();
    let blocking = pending_call(&pending, 1, "status")?;
    for id in [2, 3] {
        pending
            .lock()
            .map_err(|_| AgentError::Protocol("test pending lock poisoned".into()))?
            .insert(id, Waiter::Ordered);
    }
    let (tx, rx) = async_channel::unbounded();
    let frames = concat!(
        "{\"method\":\"session/update\",\"params\":{\"text\":\"last chunk\"}}\n",
        "{\"id\":2,\"result\":{\"stopReason\":\"end_turn\"}}\n",
        "{\"id\":1,\"result\":\"ready\"}\n",
        "{\"id\":3,\"error\":{\"code\":-32603,\"message\":\"boom\"}}\n",
    );
    read_stdout_loop(frames.as_bytes(), &pending, &tx);

    assert!(matches!(
        rx.try_recv(),
        Ok(IncomingRpc::Notification { method, .. }) if method == "session/update"
    ));
    assert!(matches!(
        rx.try_recv(),
        Ok(IncomingRpc::Response { id: 2, outcome: Ok(result) })
            if result == json!({"stopReason": "end_turn"})
    ));
    assert!(matches!(
        rx.try_recv(),
        Ok(IncomingRpc::Response { id: 3, outcome: Err(message) }) if message == "[-32603] boom"
    ));
    assert!(rx.is_empty());
    assert_eq!(blocking.wait(Duration::ZERO)?.0, json!("ready"));
    assert!(pending.lock().is_ok_and(|calls| calls.is_empty()));
    Ok(())
}

#[test]
fn timeout_and_process_exit_clear_pending_calls() -> Result<(), AgentError> {
    let pending = PendingMap::default();
    let timed_out = pending_call(&pending, 1, "slow")?;
    let exited = pending_call(&pending, 2, "running")?;
    pending
        .lock()
        .map_err(|_| AgentError::Protocol("test pending lock poisoned".into()))?
        .insert(3, Waiter::Ordered);

    assert!(matches!(
        timed_out.wait(Duration::ZERO),
        Err(AgentError::Timeout(method)) if method == "slow"
    ));
    assert!(
        pending
            .lock()
            .is_ok_and(|calls| { calls.len() == 2 && calls.contains_key(&2) })
    );

    fail_all_pending(&pending, Some(17));
    assert!(matches!(
        exited.wait(Duration::ZERO),
        Err(AgentError::ProcessExited(detail)) if detail == "exit code 17"
    ));
    assert!(pending.lock().is_ok_and(|calls| calls.is_empty()));
    Ok(())
}

#[cfg(unix)]
#[test]
fn writes_one_line_per_message_and_flushes_to_subprocess() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let (process, incoming) = JsonRpcProcess::spawn(
        Path::new("/bin/sh"),
        &[
            "-c",
            r#"for i in 1 2; do IFS= read -r line || exit 1; printf '%s\n' "$line"; done"#,
        ],
        dir.path(),
        &[],
    )?;
    let params = json!({"text": "first\nsecond"});
    let id = process.send_ordered("write", &params)?;
    process.notify("done", &Value::Null)?;

    assert_eq!(id, 1);
    assert!(matches!(
        incoming.recv_blocking(),
        Ok(IncomingRpc::ServerRequest { id, method, params: echoed })
            if id == 1 && method == "write" && echoed == params
    ));
    assert!(matches!(
        incoming.recv_blocking(),
        Ok(IncomingRpc::Notification { method, params, .. })
            if method == "done" && params.is_null()
    ));
    // The unanswered ordered request ends with the exit frame, not a synthetic response.
    assert!(matches!(
        incoming.recv_blocking(),
        Ok(IncomingRpc::Exited(Some(0)))
    ));
    Ok(())
}

#[test]
fn build_command_strips_appimage_vars_and_keeps_overrides() {
    let overrides = [(String::from("CRESO_AGENT_KEEP"), String::from("ok"))];
    let cmd = build_command(
        Path::new("agent"),
        &["--acp"],
        Path::new("."),
        &overrides,
        CpuPriority::Inherited,
    );
    let envs: HashMap<_, _> = cmd.get_envs().collect();
    for var in creso_core::child_env::APPIMAGE_VARS {
        assert_eq!(
            envs.get(std::ffi::OsStr::new(var)),
            Some(&None),
            "{var} must be removed from agent subprocess env"
        );
    }
    assert_eq!(
        envs.get(std::ffi::OsStr::new("CRESO_AGENT_KEEP")),
        Some(&Some(std::ffi::OsStr::new("ok")))
    );
}

/// Fake agent that closes its stdout and keeps running (`exec` keeps the same pid).
#[cfg(unix)]
const CLOSES_STDOUT_AND_SLEEPS: &str = "exec 1>&-; exec sleep 600";

#[cfg(unix)]
#[test]
fn shutdown_kills_an_agent_that_closed_stdout() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::{KillOnDrop, process_is_running, wait_until_gone};

    let dir = tempfile::tempdir()?;
    let (process, incoming) = JsonRpcProcess::spawn(
        Path::new("/bin/sh"),
        &["-c", CLOSES_STDOUT_AND_SLEEPS],
        dir.path(),
        &[],
    )?;
    let pid = process
        .child
        .lock()
        .map_err(|_| "child lock poisoned")?
        .as_ref()
        .map(|child| child.id())
        .ok_or("child missing")?;
    let _cleanup = KillOnDrop(pid);
    // Let the stdout reader reach end of file and start waiting for the exit.
    thread::sleep(Duration::from_millis(300));
    assert!(process_is_running(pid));

    let (done_tx, done_rx) = mpsc::channel();
    thread::spawn(move || {
        process.shutdown();
        let _ = done_tx.send(());
    });
    done_rx
        // Less than `EXIT_GRACE_AFTER_EOF`, after which the reader lets go by itself.
        .recv_timeout(Duration::from_secs(4))
        .map_err(|_| "shutdown() blocked behind the stdout reader")?;
    assert!(wait_until_gone(pid, Duration::from_secs(10)));
    assert!(matches!(
        incoming.recv_blocking(),
        Ok(IncomingRpc::Exited(None))
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn kills_an_agent_still_running_after_the_grace_period() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::{KillOnDrop, process_is_running};

    let child = crate::kept::spawn(
        Command::new("/bin/sh")
            .args(["-c", CLOSES_STDOUT_AND_SLEEPS])
            .stdout(Stdio::piped()),
    )?;
    let pid = child.id();
    let _cleanup = KillOnDrop(pid);
    let slot = Mutex::new(Some(child));

    let started = Instant::now();
    let exit_code = wait_child_exit(&slot, Duration::from_millis(200));
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert!(started.elapsed() < Duration::from_secs(60));
    assert_eq!(exit_code, None, "killed by a signal");
    assert!(slot.lock().is_ok_and(|child| child.is_none()));
    assert!(!process_is_running(pid), "reaped, not left as a zombie");
    Ok(())
}

#[cfg(unix)]
#[test]
fn waiting_for_exit_returns_the_code_and_stops_once_shutdown_took_the_child()
-> Result<(), Box<dyn std::error::Error>> {
    let child = crate::kept::spawn(Command::new("/bin/sh").args(["-c", "exit 3"]))?;
    let slot = Mutex::new(Some(child));
    assert_eq!(wait_child_exit(&slot, Duration::from_secs(60)), Some(3));
    assert!(slot.lock().is_ok_and(|child| child.is_none()));

    let started = Instant::now();
    assert_eq!(wait_child_exit(&slot, Duration::from_secs(60)), None);
    assert!(started.elapsed() < Duration::from_secs(30));
    Ok(())
}

/// Fake agent that starts a helper of its own (like a language server) and keeps running.
#[cfg(unix)]
const STARTS_A_HELPER: &str =
    "sleep 600 & echo $! > helper.pid.tmp; mv helper.pid.tmp helper.pid; exec sleep 600";

#[cfg(unix)]
#[test]
fn abort_kills_the_agent_and_on_quit_its_helpers() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support::{KillOnDrop, process_is_running, wait_until_gone};

    for scope in [StopScope::Agent, StopScope::AgentAndHelpers] {
        let dir = tempfile::tempdir()?;
        let (process, incoming) = JsonRpcProcess::spawn(
            Path::new("/bin/sh"),
            &["-c", STARTS_A_HELPER],
            dir.path(),
            &[],
        )?;
        let agent = process.pid().ok_or("child missing")?;
        let _agent_cleanup = KillOnDrop(agent);
        let deadline = Instant::now() + Duration::from_secs(60);
        let helper: u32 = loop {
            if let Ok(text) = std::fs::read_to_string(dir.path().join("helper.pid")) {
                break text.trim().parse()?;
            }
            if Instant::now() >= deadline {
                return Err("the fake agent did not start its helper".into());
            }
            thread::sleep(Duration::from_millis(10));
        };
        let _helper_cleanup = KillOnDrop(helper);

        process.abort(scope);
        assert!(process.was_aborted());
        if scope == StopScope::Agent {
            // The helper keeps stdout open, so the session's own shutdown reaps the agent.
            process.shutdown();
            assert!(
                wait_until_gone(agent, Duration::from_secs(10)),
                "agent survived"
            );
            assert!(
                process_is_running(helper),
                "closing a chat stopped a helper"
            );
        } else {
            assert!(
                wait_until_gone(agent, Duration::from_secs(10)),
                "agent survived"
            );
            assert!(
                wait_until_gone(helper, Duration::from_secs(10)),
                "helper survived"
            );
            assert!(matches!(
                incoming.recv_blocking(),
                Ok(IncomingRpc::Exited(None))
            ));
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn abort_fails_a_request_still_waiting_for_the_agent() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let (process, _incoming) = JsonRpcProcess::spawn(
        Path::new("/bin/sh"),
        &["-c", "exec sleep 600"],
        dir.path(),
        &[],
    )?;
    let caller = process.clone();
    let (done_tx, done_rx) = mpsc::channel();
    thread::spawn(move || {
        let result = caller.call("initialize", &json!({}), Duration::from_secs(20));
        let _ = done_tx.send(result);
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    while process.pending.lock().map_or(0, |pending| pending.len()) == 0 {
        if Instant::now() >= deadline {
            return Err("the request was not sent".into());
        }
        thread::sleep(Duration::from_millis(5));
    }

    process.abort(StopScope::Agent);
    let result = done_rx
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| "the request kept waiting after abort")?;
    assert!(matches!(result, Err(AgentError::ProcessExited(_))));
    Ok(())
}
