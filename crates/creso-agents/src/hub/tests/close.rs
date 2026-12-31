//! Closing a chat stops its agent, even one that closed its stdout and keeps running.

use std::thread;

use super::*;
use crate::test_support::{KillOnDrop, wait_until_gone, write_script};

/// ACP agent that answers the setup, then closes stdout and keeps running.
const CLOSES_STDOUT_AFTER_SETUP: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
for raw in sys.stdin:
    msg = json.loads(raw)
    m, rid = msg.get("method"), msg.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}}), flush=True)
    elif m == "session/new":
        with open("agent.pid", "w") as f:
            f.write(str(os.getpid()))
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "acp-1"}}), flush=True)
        os.close(1)
        time.sleep(600)
"#;

#[test]
fn closing_the_chat_stops_an_agent_that_closed_stdout() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("closes-stdout");
    write_script(&binary, CLOSES_STDOUT_AFTER_SETUP)?;

    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    let local_id = spawn_mock_session(&mut hub, temp.path(), ProviderId::Antigravity, binary, "")?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match rx.try_recv() {
            Ok(AgentEvent::Connected { .. }) => break,
            Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
            Ok(_) => {}
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(15)),
            Err(_) => return Err("the fake agent did not connect".into()),
        }
    }
    let pid: u32 = fs::read_to_string(temp.path().join("agent.pid"))?
        .trim()
        .parse()?;
    let _cleanup = KillOnDrop(pid);
    // Let the stdout reader reach end of file and start waiting for the exit.
    thread::sleep(Duration::from_millis(300));

    hub.close_session(local_id);
    hub.shutdown_all();
    drop(hub);
    // Well below the grace period after which the reader kills such an agent itself.
    assert!(
        wait_until_gone(pid, Duration::from_millis(3500)),
        "agent {pid} still running after close_session and shutdown_all"
    );
    Ok(())
}
