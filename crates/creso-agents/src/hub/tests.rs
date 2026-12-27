#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::time::{Duration, Instant};

use super::*;

#[cfg(unix)]
mod close;
#[cfg(unix)]
mod global_instructions;
#[cfg(unix)]
mod quit;
#[cfg(unix)]
mod resume;

fn live_session(cmd_tx: Sender<SessionCommand>) -> LiveSession {
    LiveSession {
        cmd_tx,
        processes: ProcessOwner::default(),
    }
}

#[test]
fn routes_commands_and_closes_only_the_selected_session() -> Result<(), Box<dyn std::error::Error>>
{
    let mut hub = AgentHub::new();
    let (first_tx, first_rx) = async_channel::unbounded();
    let (second_tx, second_rx) = async_channel::unbounded();
    hub.sessions
        .extend([(1, live_session(first_tx)), (2, live_session(second_tx))]);

    hub.cancel_turn(2)?;
    assert!(matches!(second_rx.try_recv()?, SessionCommand::CancelTurn));
    assert!(first_rx.is_empty());
    hub.close_session(2);
    assert!(matches!(second_rx.try_recv()?, SessionCommand::Close));
    assert_eq!(hub.sessions.len(), 1);
    assert!(matches!(
        hub.cancel_turn(2),
        Err(AgentError::UnknownSession(2))
    ));

    hub.shutdown_all();
    assert!(matches!(first_rx.try_recv()?, SessionCommand::Close));
    assert_eq!(hub.sessions.len(), 0);
    Ok(())
}

#[test]
fn reports_disconnected_worker_for_a_tracked_session() {
    let mut hub = AgentHub::new();
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    hub.sessions.insert(7, live_session(cmd_tx));
    drop(cmd_rx);

    assert!(matches!(
        hub.cancel_turn(7),
        Err(AgentError::ProcessExited(detail)) if detail == "session #7"
    ));
}

#[cfg(unix)]
fn write_mock_acp(dir: &std::path::Path) -> Result<PathBuf, std::io::Error> {
    let acp_script = dir.join("mock-acp");
    crate::test_support::write_script(
        &acp_script,
        r#"#!/usr/bin/env python3
import json, os, sys
provider = os.path.basename(sys.argv[0])
claude = provider == "mock-acp" and sys.argv[1:] == []
launch_args = {"pi-acp": [], "copilot": ["--acp", "--stdio"], "qwen": ["--acp"], "grok": ["agent", "stdio"]}
new_providers = ("opencode", "pi-acp", "copilot", "qwen", "grok")
assert sys.argv[1:] == ([] if claude else launch_args.get(provider, ["acp"])), sys.argv
if claude:
    assert os.environ["CLAUDE_CONFIG_DIR"] == os.getcwd()
current_model = "gemini-pro"
pending_prompt = None
for raw in sys.stdin:
    raw = raw.strip()
    if not raw: continue
    msg = json.loads(raw)
    m, rid = msg.get("method"), msg.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1, "agentInfo": {"version": "0.0.35"}, "agentCapabilities": {"promptCapabilities": {"image": True}}}}), flush=True)
    elif m == "session/new":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "acp-1", "configOptions": [{"id": "model", "category": "model", "name": "Model", "currentValue": current_model, "options": [{"value": "gemini-pro", "name": "Gemini Pro"}, {"value": "gemini-ultra", "name": "Gemini Ultra"}]}]}}), flush=True)
    elif m == "session/set_config_option":
        params = msg.get("params", {})
        if params.get("configId") == "model":
            current_model = params.get("value", current_model)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"configOptions": [{"id": "model", "category": "model", "name": "Model", "currentValue": current_model, "options": [{"value": "gemini-pro", "name": "Gemini Pro"}, {"value": "gemini-ultra", "name": "Gemini Ultra"}]}]}}), flush=True)
    elif m == "session/load" and msg["params"]["sessionId"] == "gone":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "error": {"code": -32002, "message": "Session not found"}}), flush=True)
    elif m == "session/load":
        assert claude and msg["params"]["sessionId"] == "claude-existing"
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {}}), flush=True)
    elif m == "session/prompt":
        prompt = msg["params"]["prompt"]
        if prompt == [{"type": "text", "text": "Wait for cancellation"}]:
            pending_prompt = rid
            continue
        if provider in new_providers:
            assert current_model == "gemini-ultra"
            assert prompt == [{"type": "text", "text": "Hello"}], prompt
        else:
            assert len(prompt) == 1 and prompt[0]["type"] == "image" and prompt[0]["mimeType"] == "image/png" and prompt[0]["data"], prompt
        if claude:
            print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "claude-existing", "update": {"sessionUpdate": "plan", "entries": [{"content": "Review changes", "priority": "high", "status": "in_progress"}]}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hello from ACP"}}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 200, "outputTokens": 50}}}), flush=True)
    elif m == "session/cancel":
        if pending_prompt is None:
            sys.exit("Cancellation arrived before the prompt")
        print(json.dumps({"jsonrpc": "2.0", "id": pending_prompt, "result": {"stopReason": "cancelled"}}), flush=True)
        pending_prompt = None
"#,
    )?;
    Ok(acp_script)
}

#[cfg(unix)]
fn write_mock_codex(dir: &std::path::Path) -> Result<PathBuf, std::io::Error> {
    let codex_script = dir.join("mock-codex");
    crate::test_support::write_script(
        &codex_script,
        r#"#!/usr/bin/env python3
import json, os, sys
email, used_percent = "dev@example.com", 42.0
saved_name = None
def reply(rid, result):
    print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": result}), flush=True)
def notify(method, params):
    print(json.dumps({"jsonrpc": "2.0", "method": method, "params": params}), flush=True)
for raw in sys.stdin:
    raw = raw.strip()
    if not raw: continue
    msg = json.loads(raw)
    m, rid = msg.get("method"), msg.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "mock"}}), flush=True)
    elif m == "account/read":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"account": {"email": email, "planType": "pro"}}}), flush=True)
    elif m == "account/rateLimits/read":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"rateLimits": {"primary": {"usedPercent": used_percent, "windowDurationMins": 300}}}}), flush=True)
    elif m == "model/list":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"data": [{"id": "gpt-5-codex", "displayName": "GPT-5 Codex", "isDefault": True}, {"id": "gpt-5.4", "displayName": "GPT-5.4", "isDefault": False}]}}), flush=True)
    elif m == "config/read":
        reply(rid, {"config": {"developer_instructions": "Workspace instructions.", "mcp_servers": {"example": {"enabled": True}}}})
    elif m == "thread/start" and msg["params"].get("ephemeral"):
        assert msg["params"]["config"]["mcp_servers"]["example"]["enabled"] is False
        assert msg["params"]["environments"] == []
        reply(rid, {"thread": {"id": "title-thread", "ephemeral": True}, "sandbox": {"type": "readOnly"}})
    elif m == "thread/start":
        instructions = msg["params"]["developerInstructions"]
        assert instructions.startswith("Workspace instructions.\n\n")
        assert "Prefer apply_patch" in instructions
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "thr-1"}}}), flush=True)
    elif m == "thread/resume":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "error": {"code": -32600, "message": "no rollout found"}}), flush=True)
    elif m == "thread/read":
        reply(rid, {"thread": {"id": "thr-1", "name": saved_name}})
    elif m == "thread/name/set":
        assert msg["params"] == {"threadId": "thr-1", "name": "Greet Codex"}
        saved_name = msg["params"]["name"]
        reply(rid, {})
    elif m == "turn/start" and msg["params"]["threadId"] == "title-thread":
        assert msg["params"]["input"] == [{"type": "text", "text": "Hi Codex"}]
        assert msg["params"]["outputSchema"]["required"] == ["title"]
        reply(rid, {"turn": {"id": "title-turn"}})
        notify("item/completed", {"threadId": "title-thread", "turnId": "title-turn", "item": {"type": "agentMessage", "text": json.dumps({"title": "Greet Codex"})}})
        notify("turn/completed", {"threadId": "title-thread", "turn": {"id": "title-turn", "status": "completed"}})
    elif m == "skills/list":
        skill = lambda name, enabled: {"name": name, "path": f"/skills/{name}/SKILL.md", "enabled": enabled, "scope": "repo", "description": name}
        reply(rid, {"data": [{"cwd": msg["params"]["cwds"][0], "errors": [], "skills": [skill("deploy", True), skill("old", False)]}]})
    elif m == "thread/compact/start":
        assert msg["params"] == {"threadId": "thr-1"}, msg
        reply(rid, {})
        notify("item/completed", {"threadId": "thr-1", "turnId": "compact-1", "item": {"type": "contextCompaction", "id": "c1"}})
        notify("turn/completed", {"threadId": "thr-1", "turn": {"id": "compact-1", "status": "completed"}})
    elif m == "review/start":
        assert msg["params"] == {"threadId": "thr-1", "target": {"type": "uncommittedChanges"}, "delivery": "inline"}, msg
        reply(rid, {"reviewThreadId": "thr-1", "turn": {"id": "review-1"}})
        notify("item/completed", {"threadId": "thr-1", "turnId": "review-1", "item": {"type": "exitedReviewMode", "id": "r1", "review": "No issues found."}})
        notify("turn/completed", {"threadId": "thr-1", "turn": {"id": "review-1", "status": "completed"}})
    elif m == "turn/start" and msg["params"]["input"][0]["type"] == "skill":
        assert msg["params"]["input"] == [{"type": "skill", "name": "deploy", "path": "/skills/deploy/SKILL.md"}, {"type": "text", "text": "$deploy now"}], msg
        reply(rid, {"turn": {"id": "skill-1"}})
        notify("item/agentMessage/delta", {"delta": "Deployed. "})
        notify("turn/completed", {"threadId": "thr-1", "turn": {"id": "skill-1", "status": "completed"}})
    elif m == "thread/turns/list":
        assert msg["params"] == {"threadId": "thr-1", "sortDirection": "desc", "limit": 1}
        reply(rid, {"data": [{"id": "turn-1"}]})
    elif m == "thread/revert":
        assert msg["params"] == {"threadId": "thr-1", "beforeTurnId": "turn-1"}
        reply(rid, {"thread": {"id": "thr-1"}})
    elif m == "turn/start":
        prompt = msg["params"]["input"]
        assert len(prompt) == 2 and prompt[0] == {"type": "text", "text": "Hi Codex"} and prompt[1]["type"] == "image" and prompt[1]["url"].startswith("data:image/png;base64,"), prompt
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "turn-1"}}}), flush=True)
        email, used_percent = "second@example.com", 0.0
        print(json.dumps({"jsonrpc": "2.0", "method": "account/updated", "params": {"authMode": "chatgpt", "planType": "pro"}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "item/agentMessage/delta", "params": {"delta": "Hello from Codex"}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated", "params": {"tokenUsage": {"total": {"inputTokens": 120, "outputTokens": 45}}}}), flush=True)
        with open("shared.txt", "a") as file:
            file.write("agent edit\n")
        notify("item/completed", {"threadId": "thr-1", "turnId": "turn-1", "item": {
            "type": "fileChange", "status": "completed", "id": "path-edit", "changes": [
                {"path": os.path.abspath("shared.txt"), "kind": {"type": "update", "move_path": None}, "diff": "@@ -1 +1,2 @@\n before\n+agent edit\n"}
            ]
        }})
        with open("shell.txt", "w") as file:
            file.write("shell edit\n")
        notify("item/completed", {"threadId": "thr-1", "turnId": "turn-1", "item": {
            "type": "commandExecution", "status": "completed", "id": "shell-edit"
        }})
        notify("turn/completed", {"threadId": "thr-1", "turn": {"id": "turn-1", "status": "completed"}})
"#,
    )?;
    Ok(codex_script)
}

#[cfg(unix)]
fn mock_clipboard_image() -> Result<ContextAttachment, Box<dyn std::error::Error>> {
    let rgba = image::DynamicImage::new_rgb8(1, 1);
    let mut png = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(ContextAttachment {
        label: "Screenshot".into(),
        path: PathBuf::new(),
        line_range: None,
        snippet: None,
        image: Some(crate::AttachedImage::from_bytes(png.get_ref())?),
        prompt_skill: false,
        inline_range: None,
    })
}

#[cfg(unix)]
fn spawn_mock_session(
    hub: &mut AgentHub,
    cwd: &std::path::Path,
    provider: ProviderId,
    binary: PathBuf,
    model: &str,
) -> Result<LocalSessionId, AgentError> {
    hub.spawn_session(SessionLaunchSpec {
        provider,
        binary,
        profile: None,
        cwd: cwd.to_path_buf(),
        resume_remote_id: None,
        initial_model: Some(model.into()),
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
    })
}

#[cfg(unix)]
fn spawn_mock_sessions(
    hub: &mut AgentHub,
    cwd: &std::path::Path,
) -> Result<(LocalSessionId, LocalSessionId), Box<dyn std::error::Error>> {
    let acp_script = write_mock_acp(cwd)?;
    let codex_script = write_mock_codex(cwd)?;
    let acp = spawn_mock_session(
        hub,
        cwd,
        ProviderId::Antigravity,
        acp_script,
        "gemini-ultra",
    )?;
    let codex = spawn_mock_session(hub, cwd, ProviderId::Codex, codex_script, "gpt-5.4")?;
    Ok((acp, codex))
}

#[cfg(unix)]
#[test]
fn mock_acp_and_codex_sessions_run_in_parallel() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    let (acp_id, codex_id) = spawn_mock_sessions(&mut hub, temp.path())?;
    let screenshot = mock_clipboard_image()?;

    let deadline = Instant::now() + Duration::from_secs(8);
    let (mut acp_text, mut codex_text) = (String::new(), String::new());
    let (mut acp_done, mut codex_done) = (false, false);
    let mut acp_cancelled = false;
    let (mut acp_model, mut codex_model) = (None, None);
    let (mut acp_tokens_seen, mut codex_quota_seen, mut codex_tokens_seen) = (false, false, false);

    let mut codex_title = None;
    while Instant::now() < deadline
        && !(acp_done && codex_done && !acp_text.is_empty() && codex_title.is_some())
    {
        if let Ok(event) = rx.try_recv() {
            match event {
                AgentEvent::Connected {
                    local_id,
                    config_options,
                    ..
                } => {
                    let model = config_options
                        .into_iter()
                        .find(crate::ConfigOption::is_model_option)
                        .map(|opt| opt.current_value);
                    if local_id == acp_id {
                        acp_model = model;
                        hub.send_prompt(acp_id, "Wait for cancellation".into(), Vec::new())?;
                        hub.cancel_turn(acp_id)?;
                    } else if local_id == codex_id {
                        codex_model = model;
                        hub.send_prompt(codex_id, "Hi Codex".into(), vec![screenshot.clone()])?;
                    }
                }
                AgentEvent::TextDelta { local_id, delta } if local_id == acp_id => {
                    acp_text.push_str(&delta);
                }
                AgentEvent::TextDelta { local_id, delta } if local_id == codex_id => {
                    codex_text.push_str(&delta);
                }
                AgentEvent::TitleUpdated {
                    local_id,
                    remote_session_id,
                    title,
                } if local_id == codex_id && remote_session_id == "thr-1" => {
                    codex_title = Some(title);
                }
                AgentEvent::UsageUpdated { local_id, usage } if local_id == acp_id => {
                    acp_tokens_seen |= usage.total_tokens() == 250;
                }
                AgentEvent::AccountUpdated {
                    local_id,
                    account_label,
                    usage,
                } if local_id == codex_id => {
                    codex_quota_seen |= account_label.as_deref()
                        == Some("second@example.com (pro)")
                        && usage
                            .quota_windows
                            .first()
                            .is_some_and(|window| window.used_percent.abs() < f32::EPSILON);
                }
                AgentEvent::UsageUpdated { local_id, usage } if local_id == codex_id => {
                    codex_tokens_seen |= usage.total_tokens() == 165;
                }
                AgentEvent::TurnCompleted {
                    local_id,
                    stop_reason,
                } if local_id == acp_id => {
                    if stop_reason.as_deref() == Some("cancelled") {
                        acp_cancelled = true;
                        hub.send_prompt(acp_id, String::new(), vec![screenshot.clone()])?;
                    } else {
                        acp_done = true;
                    }
                }
                AgentEvent::TurnCompleted { local_id, .. } if local_id == codex_id => {
                    codex_done = true;
                }
                _ => {}
            }
        } else {
            thread::sleep(Duration::from_millis(15));
        }
    }

    hub.shutdown_all();
    assert_eq!(acp_model.as_deref(), Some("gemini-ultra"));
    assert_eq!(codex_model.as_deref(), Some("gpt-5.4"));
    assert!(acp_cancelled);
    assert_eq!(acp_text, "Hello from ACP");
    assert_eq!(codex_text, "Hello from Codex");
    assert_eq!(codex_title.as_deref(), Some("Greet Codex"));
    assert!(acp_tokens_seen);
    assert!(codex_quota_seen);
    assert!(codex_tokens_seen);
    Ok(())
}
#[cfg(unix)]
#[test]
fn codex_rewind_restores_ignored_patch_edits_and_reports_unrecorded_tools()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    fs::write(temp.path().join(".gitignore"), "shared.txt\n")?;
    fs::write(temp.path().join("shared.txt"), "before\n")?;
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(temp.path())
            .status()
    };
    assert!(git(&["init", "--quiet"])?.success());
    assert!(git(&["check-ignore", "--quiet", "shared.txt"])?.success());
    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    let local = spawn_mock_session(
        &mut hub,
        temp.path(),
        ProviderId::Codex,
        write_mock_codex(temp.path())?,
        "gpt-5.4",
    )?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut checkpoint = None;
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(AgentEvent::Connected { .. }) => {
                hub.send_prompt(local, "Hi Codex".into(), vec![mock_clipboard_image()?])?;
            }
            Ok(AgentEvent::CodexCheckpointRecorded {
                checkpoint: recorded,
                ..
            }) => {
                checkpoint = Some(recorded);
                break;
            }
            Ok(_) => {}
            Err(_) => thread::sleep(Duration::from_millis(15)),
        }
    }
    let checkpoint = checkpoint.ok_or("Missing checkpoint from Codex")?;
    let protected = std::collections::BTreeSet::new();
    let plan = crate::RewindPlan::preview(temp.path(), &[checkpoint], &protected)?;
    assert!(plan.has_untracked_tools());
    let reply = hub.rewind(local, plan)?;
    let confirmed = reply.recv_blocking()??;
    let result = confirmed.apply(&protected);
    assert!(result.has_untracked_tools);
    assert_eq!(
        result.restored,
        [temp.path().canonicalize()?.join("shared.txt")]
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("shared.txt"))?,
        "before\n"
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("shell.txt"))?,
        "shell edit\n"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn new_providers_complete_acp_turns() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let cwd = temp.path().canonicalize()?;
    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();

    for (provider, executable) in [
        (ProviderId::OpenCode, "opencode"),
        (ProviderId::Pi, "pi-acp"),
        (ProviderId::Copilot, "copilot"),
        (ProviderId::Qwen, "qwen"),
        (ProviderId::Grok, "grok"),
    ] {
        let binary = cwd.join(executable);
        fs::rename(write_mock_acp(&cwd)?, &binary)?;
        let local_id = hub.spawn_session(SessionLaunchSpec {
            provider,
            binary,
            profile: None,
            cwd: cwd.clone(),
            resume_remote_id: None,
            initial_model: Some(String::from("gemini-ultra")),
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
        })?;

        let (mut streamed, mut completed) = (false, false);
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline && !(streamed && completed) {
            match rx.try_recv() {
                Ok(AgentEvent::Connected { config_options, .. }) => {
                    assert_eq!(
                        config_options
                            .first()
                            .map(|option| option.current_value.as_str()),
                        Some("gemini-ultra")
                    );
                    hub.send_prompt(local_id, String::from("Hello"), Vec::new())?;
                }
                Ok(AgentEvent::TextDelta { delta, .. }) => {
                    streamed |= delta == "Hello from ACP";
                }
                Ok(AgentEvent::TurnCompleted { stop_reason, .. }) => {
                    assert_eq!(stop_reason.as_deref(), Some("end_turn"));
                    completed = true;
                }
                Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
                Ok(_) => {}
                Err(_) => thread::sleep(Duration::from_millis(15)),
            }
        }
        assert!(
            streamed && completed,
            "{provider}: streamed={streamed}, completed={completed}"
        );
        hub.close_session(local_id);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn claude_resumes_with_profile_and_streams_acp_plan() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let cwd = temp.path().canonicalize()?;
    let binary = write_mock_acp(&cwd)?;
    let provider = ProviderId::Claude;
    let profile = AccountProfile {
        id: String::from("claude-work"),
        provider,
        label: String::from("Work"),
        account_hint: None,
        config_dir: Some(cwd.clone()),
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    let local_id = hub.spawn_session(SessionLaunchSpec {
        provider,
        binary,
        profile: Some(profile),
        cwd,
        resume_remote_id: Some(String::from("claude-existing")),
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
    })?;
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut plan_seen = false;
    let mut turn_completed = false;
    while Instant::now() < deadline && !(plan_seen && turn_completed) {
        match rx.try_recv() {
            Ok(AgentEvent::Connected {
                remote_session_id,
                supports_images,
                resume_failed,
                ..
            }) => {
                assert_eq!(remote_session_id, "claude-existing");
                assert_eq!(resume_failed, None);
                assert!(supports_images);
                hub.send_prompt(local_id, String::new(), vec![mock_clipboard_image()?])?;
            }
            Ok(AgentEvent::AcpPlanUpdated { todos, .. }) => {
                assert_eq!(todos.len(), 1);
                let todo = todos.first().ok_or("Expected an ACP plan entry")?;
                assert_eq!(todo.content, "Review changes");
                assert_eq!(todo.status, crate::PlanTodoStatus::InProgress);
                plan_seen = true;
            }
            Ok(AgentEvent::TurnCompleted { stop_reason, .. }) => {
                assert_eq!(stop_reason.as_deref(), Some("end_turn"));
                turn_completed = true;
            }
            Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
            Ok(_) => {}
            Err(_) => thread::sleep(Duration::from_millis(15)),
        }
    }
    assert!(plan_seen, "Claude did not stream a plan");
    assert!(turn_completed, "Claude did not complete the turn");
    Ok(())
}

#[cfg(unix)]
#[test]
fn codex_offers_skills_and_runs_slash_commands() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let mut hub = AgentHub::new();
    let rx = hub.event_receiver();
    let local = spawn_mock_session(
        &mut hub,
        temp.path(),
        ProviderId::Codex,
        write_mock_codex(temp.path())?,
        "gpt-5.4",
    )?;
    let mut prompts = ["/review", "/deploy now", "/compact"].into_iter();
    let (mut commands, mut text, mut tools) = (Vec::new(), String::new(), Vec::new());
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut finished = false;
    while Instant::now() < deadline && !finished {
        match rx.try_recv() {
            Ok(AgentEvent::CommandsUpdated { commands: list, .. }) => {
                commands = list.iter().map(|command| command.name.clone()).collect();
                hub.send_prompt(local, prompts.next().unwrap_or_default().into(), Vec::new())?;
            }
            Ok(AgentEvent::TextDelta { delta, .. }) => text.push_str(&delta),
            Ok(AgentEvent::ToolCallUpdated { tool_call, .. }) => tools.push(tool_call.summary),
            Ok(AgentEvent::TurnCompleted { .. }) => match prompts.next() {
                Some(prompt) => hub.send_prompt(local, prompt.into(), Vec::new())?,
                None => finished = true,
            },
            Ok(AgentEvent::Error { message, .. }) => return Err(message.into()),
            Ok(_) => {}
            Err(_) => thread::sleep(Duration::from_millis(15)),
        }
    }
    hub.shutdown_all();
    assert!(finished, "Codex commands did not finish");
    assert_eq!(commands, ["compact", "review", "deploy"]);
    assert_eq!(text, "No issues found.Deployed. ");
    assert_eq!(tools, ["Compact conversation"]);
    Ok(())
}

#[test]
fn interactive_launch_spec_applies_workspace_defaults_and_override() {
    let mut profiles = crate::AgentProfilesConfig::default();
    let cwd = PathBuf::from("/tmp/creso-interactive-spec");
    profiles.set_preferred_model_for_workspace(&cwd, ProviderId::Codex, "gpt-5.4");
    profiles.set_preferred_config_for_workspace(
        &cwd,
        ProviderId::Codex,
        "reasoning_effort",
        "high",
    );
    profiles.set_approval_mode_for_workspace(&cwd, ApprovalMode::Auto);
    profiles.codex_network_access = false;

    let defaulted = SessionLaunchSpec::interactive(
        ProviderId::Codex,
        PathBuf::from("/usr/bin/codex"),
        None,
        cwd.clone(),
        None,
        &profiles,
    );
    assert_eq!(defaulted.initial_model.as_deref(), Some("gpt-5.4"));
    assert_eq!(
        defaulted
            .initial_config
            .get("reasoning_effort")
            .map(String::as_str),
        Some("high")
    );
    assert_eq!(defaulted.approval_mode, ApprovalMode::Auto);
    assert!(!defaulted.codex_network_access);
    assert_eq!(defaulted.access, SessionAccess::Interactive);
    assert!(defaulted.resume_remote_id.is_none());

    let overridden = SessionLaunchSpec::interactive(
        ProviderId::Codex,
        PathBuf::from("/usr/bin/codex"),
        None,
        cwd,
        Some(String::from("gpt-5.4-mini")),
        &profiles,
    );
    assert_eq!(overridden.initial_model.as_deref(), Some("gpt-5.4-mini"));
}
