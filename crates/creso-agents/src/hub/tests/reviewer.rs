//! A Codex that keeps its own reviewer although the session names the user.

use std::thread;

use super::*;

/// Opens a chat in `mode` and returns the hub, its events up to the first error or the
/// connection, and whether it connected.
fn open_chat(
    cwd: &std::path::Path,
    mode: ApprovalMode,
) -> Result<(AgentHub, LocalSessionId, AgentEvent), Box<dyn std::error::Error>> {
    let binary = write_mock_codex(cwd)?;
    let thread = r#""result": {"thread": {"id": "thr-1"}}"#;
    let script = std::fs::read_to_string(&binary)?;
    assert!(script.contains(thread), "the mock answers thread/start");
    let reviewed = r#""result": {"thread": {"id": "thr-1"}, "approvalsReviewer": "auto_review"}"#;
    crate::test_support::write_script(&binary, &script.replace(thread, reviewed))?;
    let mut hub = AgentHub::new();
    let local_id = hub.spawn_session(SessionLaunchSpec {
        approval_mode: mode,
        extra_env: no_quota_probe(),
        ..launch_spec(ProviderId::Codex, binary, cwd.to_path_buf())
    })?;
    let event = next_event(&hub, |event| {
        matches!(
            event,
            AgentEvent::Connected { .. } | AgentEvent::Error { .. }
        )
    })?;
    Ok((hub, local_id, event))
}

fn next_event(
    hub: &AgentHub,
    wanted: impl Fn(&AgentEvent) -> bool,
) -> Result<AgentEvent, Box<dyn std::error::Error>> {
    let rx = hub.event_receiver();
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(event) if wanted(&event) => return Ok(event),
            Ok(_) => {}
            Err(_) => thread::sleep(Duration::from_millis(15)),
        }
    }
    Err("the event did not arrive".into())
}

fn is_refusal(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::Error { message, .. } if message.contains("Ask mode"))
}

#[test]
fn a_chat_in_ask_does_not_open() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let (_hub, _, event) = open_chat(temp.path(), ApprovalMode::Ask)?;
    assert!(is_refusal(&event), "{event:?}");
    Ok(())
}

#[test]
fn switching_to_ask_stops_the_chat_until_it_leaves_ask() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let (hub, local_id, event) = open_chat(temp.path(), ApprovalMode::Auto)?;
    assert!(matches!(event, AgentEvent::Connected { .. }), "{event:?}");
    let turn_or_error = |event: &AgentEvent| {
        matches!(
            event,
            AgentEvent::Error { .. } | AgentEvent::TurnCompleted { .. }
        )
    };

    hub.set_approval_mode(local_id, ApprovalMode::Ask)?;
    assert!(is_refusal(&next_event(&hub, turn_or_error)?));
    for prompt in ["/review", "/deploy now"] {
        hub.send_prompt(local_id, prompt.into(), Vec::new())?;
        assert!(is_refusal(&next_event(&hub, turn_or_error)?), "{prompt}");
        let ended = next_event(&hub, turn_or_error)?;
        assert!(
            matches!(&ended, AgentEvent::TurnCompleted { stop_reason, .. } if stop_reason.as_deref() == Some("error")),
            "{prompt}: {ended:?}"
        );
    }

    hub.set_approval_mode(local_id, ApprovalMode::Auto)?;
    hub.send_prompt(local_id, "/review".into(), Vec::new())?;
    let ended = next_event(&hub, turn_or_error)?;
    assert!(
        matches!(ended, AgentEvent::TurnCompleted { .. }),
        "{ended:?}"
    );
    Ok(())
}
