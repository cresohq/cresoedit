//! The global `AGENTS.md` reaches agents without a system prompt channel in the first message.

use std::thread;

use super::*;

/// Answers every prompt with its own text.
fn write_echo_acp(dir: &std::path::Path) -> Result<PathBuf, std::io::Error> {
    let script = dir.join("echo-acp");
    crate::test_support::write_script(
        &script,
        r#"#!/usr/bin/env python3
import json, sys
for raw in sys.stdin:
    if not raw.strip(): continue
    msg = json.loads(raw)
    m, rid = msg.get("method"), msg.get("id")
    result = {}
    if m == "initialize":
        result = {"protocolVersion": 1, "agentCapabilities": {}}
    elif m == "session/new":
        result = {"sessionId": "echo-1"}
    elif m == "session/prompt":
        text = msg["params"]["prompt"][0]["text"]
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}}), flush=True)
        result = {"stopReason": "end_turn"}
    if rid is not None:
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": result}), flush=True)
"#,
    )?;
    Ok(script)
}

/// What the agent received for each of `prompts`, sent one after the other. `resume` continues
/// a stored session.
fn received(
    resume: Option<&str>,
    prompts: &[&str],
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let instructions = temp.path().join("AGENTS.md");
    std::fs::write(&instructions, "Answer in German.")?;
    let binary = write_echo_acp(temp.path())?;
    let mut hub = AgentHub::new().with_global_instructions(instructions);
    let rx = hub.event_receiver();
    let local_id = hub.spawn_session(SessionLaunchSpec {
        provider: ProviderId::Cursor,
        binary,
        profile: None,
        cwd: temp.path().to_path_buf(),
        resume_remote_id: resume.map(str::to_owned),
        initial_model: None,
        initial_config: BTreeMap::new(),
        approval_mode: ApprovalMode::Ask,
        codex_network_access: true,
        oneshot_text: false,
        access: crate::SessionAccess::Interactive,
        extra_env: vec![(
            String::from(crate::quota::DISABLE_QUOTA_PROBE_ENV),
            String::from("1"),
        )],
        restore_cwd: None,
        mcp_servers: Vec::new(),
        system_instructions: None,
        prompt_suggestions: false,
    })?;
    let mut waiting = prompts.iter();
    let mut answers = Vec::new();
    let mut answer = String::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(AgentEvent::TextDelta { delta, .. }) => {
                answer.push_str(&delta);
                continue;
            }
            Ok(AgentEvent::Connected { .. }) => {}
            Ok(AgentEvent::TurnCompleted { .. }) => answers.push(std::mem::take(&mut answer)),
            Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
            Ok(_) => continue,
            Err(_) => {
                thread::sleep(Duration::from_millis(15));
                continue;
            }
        }
        let Some(prompt) = waiting.next() else {
            hub.close_session(local_id);
            return Ok(answers);
        };
        hub.send_prompt(local_id, (*prompt).to_owned(), Vec::new())?;
    }
    Err("the agent did not answer".into())
}

#[test]
fn only_the_first_message_that_can_carry_them_has_the_instructions()
-> Result<(), Box<dyn std::error::Error>> {
    let answers = received(None, &["/compact", "Hello", "Again"])?;
    let [command, first, second] = answers.as_slice() else {
        return Err(format!("unexpected answers: {answers:?}").into());
    };
    assert_eq!(command, "/compact");
    assert!(first.contains("Answer in German."), "{first}");
    assert_eq!(crate::creso_mcp::delegation::strip_note(first), "Hello");
    assert_eq!(second, "Again");
    Ok(())
}

#[test]
fn a_restored_session_does_not_get_them_again() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(received(Some("echo-1"), &["Hello"])?, ["Hello"]);
    Ok(())
}
