//! Quitting or closing a chat while its agent still starts stops the agent right away. Quitting
//! also stops the agent's own helpers, but not shared services that detached from it.

use std::thread;

use super::*;
use crate::test_support::{KillOnDrop, process_is_running, wait_until_gone, write_script};

/// ACP agent that starts a helper of its own and a detached service, then never answers
/// `initialize`, like an agent that is still connecting.
const SLOW_STARTING_AGENT: &str = r#"#!/usr/bin/env python3
import os, subprocess, time
helper = subprocess.Popen(["sleep", "600"])
service = subprocess.Popen(
    ["sleep", "600"],
    start_new_session=True,
    stdin=subprocess.DEVNULL,
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
with open("pids.tmp", "w") as f:
    f.write(f"{os.getpid()} {helper.pid} {service.pid}")
os.rename("pids.tmp", "pids")
time.sleep(600)
"#;

/// Agent, dedicated helper, and detached service.
struct Pids {
    agent: u32,
    helper: u32,
    service: u32,
}

fn wait_for_pids(dir: &std::path::Path) -> Result<Pids, Box<dyn std::error::Error>> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Ok(text) = fs::read_to_string(dir.join("pids")) {
            let pids: Vec<u32> = text
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()?;
            if let [agent, helper, service] = pids.as_slice() {
                return Ok(Pids {
                    agent: *agent,
                    helper: *helper,
                    service: *service,
                });
            }
            return Err(format!("unexpected pid file: {text}").into());
        }
        if Instant::now() >= deadline {
            return Err("the fake agent did not start".into());
        }
        thread::sleep(Duration::from_millis(15));
    }
}

fn stops_a_connecting_agent(
    stop: impl FnOnce(&mut AgentHub, LocalSessionId),
    stops_helpers: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("slow-agent");
    write_script(&binary, SLOW_STARTING_AGENT)?;

    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    let local_id = spawn_mock_session(&mut hub, temp.path(), ProviderId::Cursor, binary, "")?;
    let pids = wait_for_pids(temp.path())?;
    let _cleanup = [pids.agent, pids.helper, pids.service].map(KillOnDrop);

    let started = Instant::now();
    stop(&mut hub, local_id);
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "stopping waited for the agent"
    );
    // Far below the 20-second `initialize` timeout the session thread is blocked in.
    assert!(
        wait_until_gone(pids.agent, Duration::from_millis(1500)),
        "agent {} still running",
        pids.agent
    );
    if stops_helpers {
        assert!(
            wait_until_gone(pids.helper, Duration::from_millis(1500)),
            "helper {} of the agent still running",
            pids.helper
        );
    } else {
        assert!(
            process_is_running(pids.helper),
            "closing a chat stopped a process its agent started"
        );
    }
    assert!(
        process_is_running(pids.service),
        "a detached shared service was stopped"
    );

    // The closed chat reports nothing about its killed agent.
    thread::sleep(Duration::from_millis(300));
    while let Ok(event) = rx.try_recv() {
        assert!(
            !matches!(
                event,
                AgentEvent::Error { .. } | AgentEvent::Exited { .. } | AgentEvent::Connected { .. }
            ),
            "closed session reported {event:?}"
        );
    }
    Ok(())
}

#[test]
fn quitting_stops_an_agent_that_is_still_connecting() -> Result<(), Box<dyn std::error::Error>> {
    stops_a_connecting_agent(|hub, _| hub.shutdown_all(), true)
}

#[test]
fn closing_the_chat_stops_an_agent_that_is_still_connecting()
-> Result<(), Box<dyn std::error::Error>> {
    stops_a_connecting_agent(AgentHub::close_session, false)
}

#[test]
fn quitting_stops_helpers_left_behind_by_a_closed_chat() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("slow-agent");
    write_script(&binary, SLOW_STARTING_AGENT)?;

    let mut hub = AgentHub::new();
    let local_id = spawn_mock_session(&mut hub, temp.path(), ProviderId::Cursor, binary, "")?;
    let pids = wait_for_pids(temp.path())?;
    let _cleanup = [pids.agent, pids.helper, pids.service].map(KillOnDrop);

    // Parking or closing the chat stops only the agent.
    hub.close_session(local_id);
    assert!(wait_until_gone(pids.agent, Duration::from_millis(1500)));
    assert!(process_is_running(pids.helper));

    hub.shutdown_all();
    assert!(
        wait_until_gone(pids.helper, Duration::from_millis(1500)),
        "helper {} of the parked agent survived quitting",
        pids.helper
    );
    assert!(
        process_is_running(pids.service),
        "a detached shared service was stopped"
    );
    Ok(())
}
