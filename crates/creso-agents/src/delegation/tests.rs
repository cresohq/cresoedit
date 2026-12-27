//! Whole runs against a fake host.

pub(super) mod host;

use std::path::Path;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use serde_json::{Value, json};

use self::host::{FakeHost, PROJECT};
use super::history::LIFETIME;
use super::permission::{clear_routed, is_routed_from, parse_routed_permission, route_permission};
use super::{
    ChildChange, DelegationCall, DelegationHost as _, Timer, answer_routed_permission,
    cancel_orphans, cancel_runs_of, close_stray_child, dispatch_wake, end_foreground_runs,
    fail_child, finish_child_turn, forget_project, mirror_child_change, next_note, start, stop_run,
    surface_prompt_of,
};
use crate::creso_mcp::delegation::DelegationRequest;
use crate::{
    AgentEvent, AgentRunState, ApprovalMode, ChatMessageRole, LocalSessionId, PermissionOption,
    PermissionOptionKind, PermissionRequest, ProviderId, SessionAccess, SubagentState,
    ToolCallInfo, ToolCallStatus,
};

type Reply = Receiver<Result<Value, String>>;

fn project() -> &'static Path {
    Path::new(PROJECT)
}

/// Calls delegation tool `tool` from the chat.
fn call(host: &mut FakeHost, tool: &str, arguments: &Value) -> Result<Reply, String> {
    let (reply, answer) = sync_channel(1);
    let call = DelegationCall {
        project: project().to_path_buf(),
        chat_id: "chat".into(),
        request: DelegationRequest::parse(tool, arguments)?,
        settings: host.settings.clone(),
        reply,
    };
    start(host, call);
    Ok(answer)
}

fn delegate(host: &mut FakeHost, role: &str, background: bool) -> Result<Reply, String> {
    let arguments = json!({"task": "Do it", "role": role, "background": background});
    call(host, "delegate_task", &arguments)
}

/// Starts a background run and returns its id.
fn background_run(host: &mut FakeHost) -> Result<u64, String> {
    let reply = answer(&delegate(host, "implement", true)?)?;
    reply
        .get("run_id")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("no run id in {reply}"))
}

fn answer(reply: &Reply) -> Result<Value, String> {
    reply.try_recv().map_err(|_| String::from("no answer"))?
}

fn status(value: &Value) -> Option<&str> {
    value.get("status").and_then(Value::as_str)
}

/// The subagent answers `text` and its turn ends.
fn complete(host: &mut FakeHost, child: LocalSessionId, text: &str) {
    if let Some(session) = host.session_mut(project(), child) {
        session.push(ChatMessageRole::User, "task", Vec::new());
        session.push(ChatMessageRole::Assistant, text, Vec::new());
        session.run_state = AgentRunState::Idle;
    }
    assert!(finish_child_turn(host, project(), child, false));
}

fn idle_chat(host: &mut FakeHost) {
    if let Some(chat) = host.chat_mut(project(), "chat") {
        chat.run_state = AgentRunState::Idle;
    }
}

/// State and text of the cards in the chat.
fn cards(host: &FakeHost) -> Vec<(Option<SubagentState>, Option<String>)> {
    host.chat(project(), "chat")
        .into_iter()
        .flat_map(|chat| &chat.messages)
        .flat_map(|message| &message.tool_calls)
        .filter_map(|call| call.subagent.as_ref())
        .map(|info| (info.state, info.answer.clone()))
        .collect()
}

fn active(host: &FakeHost) -> Option<usize> {
    host.chat(project(), "chat")
        .map(|chat| chat.delegation.active)
}

fn has_session(host: &FakeHost, local_id: LocalSessionId) -> bool {
    host.session(project(), local_id).is_some()
}

fn request(id: &str) -> PermissionRequest {
    PermissionRequest {
        request_id: id.into(),
        title: "Run cargo test".into(),
        detail: String::new(),
        tool_name: None,
        command: Some("cargo test".into()),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![PermissionOption {
            option_id: "allow".into(),
            label: "Allow".into(),
            kind: PermissionOptionKind::AllowOnce,
        }],
    }
}

#[test]
fn a_finished_run_answers_the_call_and_keeps_its_session() -> Result<(), String> {
    let mut host = FakeHost::new();
    let reply = delegate(&mut host, "review", false)?;
    assert!(answer(&reply).is_err());
    assert_eq!(active(&host), Some(1));
    // A review prefers another provider than the chat's, and only reads.
    let spec = host.spawned.first().ok_or("not started")?;
    assert_eq!(spec.provider, ProviderId::Codex);
    assert_eq!(spec.access, SessionAccess::ReadOnly);
    assert_eq!(spec.approval_mode, ApprovalMode::Ask);
    assert!(spec.mcp_servers.is_empty() && !spec.codex_network_access);
    assert!(
        host.prompts
            .first()
            .is_some_and(|(id, prompt)| *id == 101 && prompt.ends_with("Task:\nDo it"))
    );

    host.now += Duration::from_secs(5);
    complete(&mut host, 101, "Looks good.");
    let result = answer(&reply)?;
    assert_eq!(status(&result), Some("completed"));
    assert_eq!(result.get("answer"), Some(&json!("Looks good.")));
    assert_eq!(result.get("duration_seconds"), Some(&json!(5)));
    assert_eq!(
        cards(&host),
        vec![(Some(SubagentState::Completed), Some("Looks good.".into()))]
    );
    assert_eq!((active(&host), host.ended), (Some(0), 1));
    // Only the timer of the open session is left; it closes the session.
    let timers: Vec<_> = host.timers.clone().into_iter().collect();
    let [(timer @ Timer::Session(_), LIFETIME)] = timers.as_slice() else {
        return Err(format!("unexpected timers {timers:?}"));
    };
    host.fire(*timer);
    assert!(!has_session(&host, 101));
    assert!(host.timers.is_empty());
    Ok(())
}

#[test]
fn subagents_get_the_chats_rights_but_never_more() -> Result<(), String> {
    let mut host = FakeHost::new();
    delegate(&mut host, "implement", false)?;
    if let Some(chat) = host.chat_mut(project(), "chat") {
        chat.full_auto = true;
    }
    host.settings.max_parallel = 3;
    delegate(&mut host, "implement", false)?;
    // A read-only role stays read-only in an unattended chat, also when the call says otherwise.
    call(
        &mut host,
        "delegate_task",
        &json!({"task": "x", "role": "review", "read_only": false}),
    )?;
    let default_mode = host.profiles.approval_mode_for_workspace(project());
    let rights: Vec<_> = host
        .spawned
        .iter()
        .map(|spec| (spec.approval_mode, spec.access))
        .collect();
    assert_eq!(
        rights,
        vec![
            (default_mode, SessionAccess::for_chat(false)),
            (ApprovalMode::AutoApprove, SessionAccess::for_chat(true)),
            (ApprovalMode::Ask, SessionAccess::ReadOnly),
        ]
    );
    let full_auto: Vec<_> = host.sessions.iter().skip(1).map(|s| s.full_auto).collect();
    assert_eq!(full_auto, vec![false, true, false]);

    // A subagent cannot delegate, even if it could call the tool.
    if let Some(child) = host.session_mut(project(), 101) {
        child.hidden = false;
        child.chat_id = "child".into();
        child.delegation.enabled = true;
    }
    let (tx, reply) = sync_channel(1);
    let nested = DelegationCall {
        project: project().to_path_buf(),
        chat_id: "child".into(),
        request: DelegationRequest::parse("delegate_task", &json!({"task": "x"}))?,
        settings: host.settings.clone(),
        reply: tx,
    };
    start(&mut host, nested);
    assert_eq!(
        answer(&reply)?.get("error"),
        Some(&json!("This chat cannot delegate subtasks."))
    );
    assert_eq!(host.spawned.len(), 3);
    Ok(())
}

#[test]
fn refused_calls_start_nothing() -> Result<(), String> {
    let error = |reply: Reply| {
        answer(&reply).map(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
    };
    let mut host = FakeHost::new();
    host.settings.max_parallel = 1;
    background_run(&mut host)?;
    let refused = error(delegate(&mut host, "implement", false)?)?;
    assert_eq!(
        refused.as_deref(),
        Some("1 delegated subagents are already running (limit 1). Wait for one to finish.")
    );

    let mut host = FakeHost::new();
    let refused = error(call(&mut host, "get_task_status", &json!({"run_id": 5}))?)?;
    assert!(refused.is_some_and(|text| text.starts_with("Unknown run in this chat.")));
    if let Some(chat) = host.chat_mut(project(), "chat") {
        chat.delegation.enabled = false;
    }
    let refused = error(delegate(&mut host, "review", false)?)?;
    assert_eq!(
        refused.as_deref(),
        Some("Delegation is turned off for this chat.")
    );
    host.settings.enabled = false;
    assert!(error(delegate(&mut host, "review", false)?)?.is_some());
    assert!(host.spawned.is_empty() && host.book.is_none());
    Ok(())
}

#[test]
fn a_failed_subagent_is_closed_and_reported() -> Result<(), String> {
    let mut host = FakeHost::new();
    let reply = delegate(&mut host, "implement", false)?;
    assert!(fail_child(&mut host, project(), 101, "Connection lost"));
    let result = answer(&reply)?;
    assert_eq!(status(&result), Some("failed"));
    assert_eq!(result.get("error"), Some(&json!("Connection lost")));
    assert_eq!(
        cards(&host),
        vec![(Some(SubagentState::Failed), Some("Connection lost".into()))]
    );
    assert!(!has_session(&host, 101) && host.timers.is_empty());
    assert!(!fail_child(&mut host, project(), 1, "own error"));
    Ok(())
}

#[test]
fn the_time_limit_ends_a_run_once() -> Result<(), String> {
    let mut host = FakeHost::new();
    let reply = delegate(&mut host, "implement", false)?;
    let timer = *host.timers.keys().next().ok_or("no timer")?;
    // A limit changed meanwhile does not touch a run going on.
    host.settings.timeout_minutes = 60;
    host.fire(timer);
    let result = answer(&reply)?;
    assert_eq!(status(&result), Some("timed_out"));
    assert_eq!(result.get("duration_seconds"), Some(&json!(900)));
    assert_eq!(
        result.get("error"),
        Some(&json!(
            "The subagent ran longer than the time limit (15 min) and was stopped."
        ))
    );
    assert!(!has_session(&host, 101) && host.timers.is_empty());
    super::on_timer(&mut host, timer);
    assert_eq!((active(&host), host.ended), (Some(0), 1));
    Ok(())
}

#[test]
fn runs_stop_by_tool_by_card_and_with_their_turn() -> Result<(), String> {
    let mut host = FakeHost::new();
    let id = background_run(&mut host)?;
    let result = answer(&call(&mut host, "cancel_task", &json!({"run_id": id}))?)?;
    assert_eq!(status(&result), Some("cancelled"));

    let reply = delegate(&mut host, "implement", false)?;
    let card = host
        .chat(project(), "chat")
        .and_then(|chat| chat.messages.last())
        .and_then(|message| message.tool_calls.first())
        .map(|call| call.call_id.clone())
        .ok_or("no card")?;
    stop_run(&mut host, project(), 1, "another card");
    assert!(answer(&reply).is_err());
    stop_run(&mut host, project(), 1, &card);
    assert_eq!(
        answer(&reply)?.get("error"),
        Some(&json!("Stopped by the user."))
    );

    // The turn's end stops only what it waited on; stopping it stops everything, silently.
    let waited = delegate(&mut host, "implement", false)?;
    background_run(&mut host)?;
    end_foreground_runs(&mut host, project(), 1);
    assert_eq!(
        answer(&waited)?.get("error"),
        Some(&json!("The delegating turn ended."))
    );
    assert_eq!(active(&host), Some(1));
    idle_chat(&mut host);
    cancel_runs_of(&mut host, project(), 1);
    assert_eq!(active(&host), Some(0));
    assert_eq!(host.wakes.len(), 0);
    assert_eq!(host.sessions.len(), 1);
    Ok(())
}

#[test]
fn closing_the_chat_or_project_ends_everything() -> Result<(), String> {
    let mut host = FakeHost::new();
    background_run(&mut host)?;
    complete(&mut host, 101, "Done.");
    let reply = delegate(&mut host, "implement", false)?;
    assert_eq!(host.sessions.len(), 3);
    cancel_orphans(&mut host, project());
    assert_eq!(host.sessions.len(), 3, "the chat is still open");
    host.sessions.retain(|session| session.local_id != 1);
    cancel_orphans(&mut host, project());
    assert_eq!(
        answer(&reply)?.get("error"),
        Some(&json!("The delegating chat was closed."))
    );
    assert!(host.sessions.is_empty() && host.timers.is_empty());

    let mut host = FakeHost::new();
    let id = background_run(&mut host)?;
    complete(&mut host, 101, "Done.");
    forget_project(&mut host, project());
    assert!(host.timers.is_empty());
    let status = answer(&call(&mut host, "get_task_status", &json!({"run_id": id}))?)?;
    assert!(status.get("error").is_some());
    Ok(())
}

#[test]
fn a_usage_limit_moves_the_run_to_the_next_agent_once() -> Result<(), String> {
    let mut host = FakeHost::new();
    let reply = delegate(&mut host, "review", false)?;
    host.settings.timeout_minutes = 30;
    if let Some(chat) = host.chat_mut(project(), "chat") {
        chat.prompts
            .push(route_permission(&request("r"), 101, "Codex"));
        chat.run_state = AgentRunState::WaitingForApproval;
    }
    assert!(fail_child(
        &mut host,
        project(),
        101,
        "Usage limit reached."
    ));
    assert!(answer(&reply).is_err());
    assert_eq!(
        host.spawned.iter().map(|s| s.provider).collect::<Vec<_>>(),
        vec![ProviderId::Codex, ProviderId::Claude]
    );
    assert!(!has_session(&host, 101) && has_session(&host, 102));
    assert_eq!(
        host.timers.values().collect::<Vec<_>>(),
        vec![&Duration::from_mins(30)]
    );
    let cards_now = cards(&host);
    assert_eq!(cards_now.len(), 1);
    assert!(cards_now.first().is_some_and(|(state, note)| {
        *state == Some(SubagentState::Running)
            && note
                .as_ref()
                .is_some_and(|n| n.contains("retried the task on Claude Code"))
    }));
    // The prompt of the agent that is gone does not block the chat.
    let chat = host.chat(project(), "chat").ok_or("chat gone")?;
    assert_eq!(chat.prompts.len(), 0);
    assert_eq!(chat.run_state, AgentRunState::Working);

    // The second limit ends it: the agent does the task itself.
    assert!(fail_child(
        &mut host,
        project(),
        102,
        "Usage limit reached."
    ));
    let result = answer(&reply)?;
    assert_eq!(status(&result), Some("skipped"));
    assert!(result.get("note").is_some());
    assert_eq!(host.spawned.len(), 2);
    Ok(())
}

#[test]
fn known_limits_skip_an_agent_and_show_why() -> Result<(), String> {
    let mut host = FakeHost::new();
    host.settings.targets.truncate(1);
    let mut codex = host::FakeSession::new(7, "other", ProviderId::Codex);
    codex.run_state = AgentRunState::Error;
    host.sessions.push(codex);
    super::note_usage_limit(&mut host, project(), 7, Some("Usage limit reached."));
    let result = answer(&delegate(&mut host, "review", false)?)?;
    assert_eq!(status(&result), Some("skipped"));
    assert_eq!(
        cards(&host).first().and_then(|(state, _)| *state),
        Some(SubagentState::Skipped)
    );
    let note = next_note(&host, project(), 1).ok_or("no note")?;
    assert!(note.text().contains("no agent is ready"));

    super::clear_known_limit(&mut host, ProviderId::Codex, None);
    let profile = host
        .profiles
        .active_profile(ProviderId::Codex)
        .map(|p| p.id.clone());
    super::clear_known_limit(&mut host, ProviderId::Codex, profile.as_deref());
    assert!(answer(&delegate(&mut host, "review", false)?).is_err());
    assert_eq!(host.spawned.len(), 1);
    Ok(())
}

#[test]
fn background_runs_wake_an_idle_chat() -> Result<(), String> {
    let mut host = FakeHost::new();
    let first = background_run(&mut host)?;
    let second = background_run(&mut host)?;
    complete(&mut host, 101, "One.");
    assert_eq!(host.wakes.len(), 0);
    // The chat still works: the message waits for its turn to end.
    complete(&mut host, 102, "Two.");
    assert_eq!(host.wakes.len(), 0);
    idle_chat(&mut host);
    dispatch_wake(&mut host, project(), 1);
    let wake = host.wakes.first().ok_or("no wake")?;
    assert!(wake.contains(&format!("#{first} completed, #{second} completed")));
    dispatch_wake(&mut host, project(), 1);
    assert_eq!(host.wakes.len(), 1);

    host.settings.wake_on_finish = false;
    background_run(&mut host)?;
    complete(&mut host, 103, "Three.");
    assert_eq!(host.wakes.len(), 1);
    Ok(())
}

#[test]
fn waits_answer_for_any_for_all_and_on_timeout() -> Result<(), String> {
    let mut host = FakeHost::new();
    let ids = [background_run(&mut host)?, background_run(&mut host)?];
    let wait = |host: &mut FakeHost, mode: &str, seconds: u64| {
        let arguments = json!({"run_ids": ids, "mode": mode, "timeout_seconds": seconds});
        call(host, "wait_for_tasks", &arguments)
    };
    let states = |value: &Value| {
        value
            .get("runs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(status)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let is_wait = |timer: &Timer| matches!(timer, Timer::Wait(_));
    let any = wait(&mut host, "any", 60)?;
    let all = wait(&mut host, "all", 60)?;
    if let Some(child) = host.session_mut(project(), 102) {
        let search = ToolCallInfo {
            summary: "Search".into(),
            ..ToolCallInfo::default()
        };
        child.push(ChatMessageRole::Assistant, "", vec![search]);
    }
    complete(&mut host, 101, "One.");
    let answered = answer(&any)?;
    assert_eq!(states(&answered), ["completed", "running"]);
    assert_eq!(
        answered.pointer("/runs/1/tool_calls"),
        Some(&json!(["Search"]))
    );
    assert!(answer(&all).is_err());

    // The timer of the answered wait is gone; the other answers with what there is.
    let waits: Vec<_> = host.timers.keys().copied().filter(is_wait).collect();
    assert_eq!(waits.len(), 1);
    for timer in waits {
        host.fire(timer);
    }
    assert_eq!(states(&answer(&all)?), ["completed", "running"]);
    assert!(!host.timers.keys().any(is_wait));

    let poll = wait(&mut host, "all", 0)?;
    assert_eq!(states(&answer(&poll)?), ["completed", "running"]);
    let all = wait(&mut host, "all", 60)?;
    idle_chat(&mut host);
    complete(&mut host, 102, "Two.");
    assert_eq!(states(&answer(&all)?), ["completed", "completed"]);
    assert!(host.wakes.is_empty(), "the waiting agent needs no wake");
    Ok(())
}

#[test]
fn follow_ups_reuse_the_session_until_it_expires() -> Result<(), String> {
    let mut host = FakeHost::new();
    let first = background_run(&mut host)?;
    complete(&mut host, 101, "One.");
    let ask = |host: &mut FakeHost, id: u64| {
        call(
            host,
            "continue_task",
            &json!({"run_id": id, "message": "Why?"}),
        )
    };
    let reply = ask(&mut host, first)?;
    assert_eq!(host.prompts.last(), Some(&(101, String::from("Why?"))));
    assert!(!host.timers.contains_key(&Timer::Session(first)));
    complete(&mut host, 101, "Because.");
    let result = answer(&reply)?;
    let second = result
        .get("run_id")
        .and_then(Value::as_u64)
        .ok_or("no id")?;
    assert_ne!(first, second);
    assert_eq!(result.get("answer"), Some(&json!("Because.")));
    assert_eq!(
        cards(&host),
        vec![(
            Some(SubagentState::Completed),
            Some("One.\n\nFollow-up\nWhy?\n\nBecause.".into())
        )]
    );
    assert_eq!(host.spawned.len(), 1);

    let ended = |reply: Reply| {
        answer(&reply).map(|v| {
            v.get("error")
                .and_then(Value::as_str)
                .is_some_and(|e| e.starts_with("The session ended."))
        })
    };
    assert!(ended(ask(&mut host, first)?)?);
    host.fire(Timer::Session(second));
    assert!(!has_session(&host, 101));
    assert!(ended(ask(&mut host, second)?)?);
    Ok(())
}

#[test]
fn a_finished_subagent_that_starts_again_is_closed() -> Result<(), String> {
    let mut host = FakeHost::new();
    background_run(&mut host)?;
    let event = AgentEvent::ToolCallUpdated {
        local_id: 101,
        tool_call: ToolCallInfo::default(),
    };
    assert!(!close_stray_child(&mut host, project(), 101, &event));
    complete(&mut host, 101, "Done.");
    assert!(close_stray_child(&mut host, project(), 101, &event));
    assert!(!has_session(&host, 101));
    assert!(!close_stray_child(&mut host, project(), 1, &event));
    Ok(())
}

#[test]
fn tool_calls_show_inside_the_card() -> Result<(), String> {
    let mut host = FakeHost::new();
    background_run(&mut host)?;
    let read = ToolCallInfo {
        call_id: "t1".into(),
        status: ToolCallStatus::Running,
        ..ToolCallInfo::default()
    };
    if let Some(child) = host.session_mut(project(), 101) {
        child.push(ChatMessageRole::Assistant, "", vec![read]);
    }
    let change = ChildChange::ToolCall("t1".into());
    mirror_child_change(&mut host, project(), 101, &change);
    let calls = host
        .chat(project(), "chat")
        .and_then(|chat| chat.messages.first())
        .map_or_default(|message| message.tool_calls.clone());
    let [card, inner] = calls.as_slice() else {
        return Err(format!("unexpected calls {calls:?}"));
    };
    assert_eq!(inner.call_id, format!("{}/t1", card.call_id));
    Ok(())
}

#[test]
fn prompts_go_to_the_chat_and_answers_to_the_subagent() -> Result<(), String> {
    let mut host = FakeHost::new();
    background_run(&mut host)?;
    background_run(&mut host)?;
    for child in [101, 102] {
        if let Some(session) = host.session_mut(project(), child) {
            session.prompts.push(request("req"));
            session.run_state = AgentRunState::WaitingForApproval;
        }
        mirror_child_change(&mut host, project(), child, &ChildChange::Permission);
    }
    let shown = |host: &FakeHost| {
        host.chat(project(), "chat")
            .and_then(|chat| chat.prompts.first())
            .cloned()
    };
    let first = shown(&host).ok_or("no prompt")?;
    assert!(is_routed_from(&first, 101));
    let allow = String::from("allow");
    let own = answer_routed_permission(&mut host, project(), 1, "req", allow.clone());
    assert!(own.is_none(), "the chat's own prompts are not routed");
    let stranger =
        answer_routed_permission(&mut host, project(), 102, &first.request_id, allow.clone());
    assert!(stranger.is_none() && host.answers.is_empty());

    let sent = answer_routed_permission(&mut host, project(), 1, &first.request_id, allow.clone());
    assert!(matches!(sent, Some(Ok(()))));
    assert_eq!(host.answers, vec![(101, String::from("req"), allow)]);
    let child = host.session(project(), 101).ok_or("child gone")?;
    assert_eq!(child.run_state, AgentRunState::Working);
    // The next subagent's prompt follows, and goes away with its run.
    assert!(shown(&host).is_some_and(|prompt| is_routed_from(&prompt, 102)));
    assert!(fail_child(&mut host, project(), 102, "Connection lost"));
    assert!(shown(&host).is_none());
    let chat = host.chat(project(), "chat").ok_or("chat gone")?;
    assert_eq!(chat.run_state, AgentRunState::Working);

    // A prompt that came while the chat showed its own appears once that is answered.
    if let Some(chat) = host.chat_mut(project(), "chat") {
        chat.prompts.push(request("own"));
    }
    if let Some(child) = host.session_mut(project(), 101) {
        child.prompts.push(request("later"));
    }
    mirror_child_change(&mut host, project(), 101, &ChildChange::Permission);
    assert!(shown(&host).is_some_and(|prompt| prompt.request_id == "own"));
    if let Some(chat) = host.chat_mut(project(), "chat") {
        chat.prompts.clear();
    }
    surface_prompt_of(&mut host, project(), 1);
    assert!(shown(&host).is_some_and(|prompt| is_routed_from(&prompt, 101)));
    Ok(())
}

#[test]
fn permissions_are_labeled_and_routed_back() {
    let request = request("req:42");
    let routed = route_permission(&request, 9, "Cursor · Work");
    assert_eq!(routed.title, "Subagent Cursor · Work: Run cargo test");
    assert_eq!(routed.command, request.command);
    assert_eq!(
        parse_routed_permission(&routed.request_id),
        Some((9, "req:42"))
    );
    assert!(is_routed_from(&routed, 9));
    assert!(!is_routed_from(&routed, 8));
    assert!(!is_routed_from(&request, 9));
    assert_eq!(parse_routed_permission("req:42"), None);
    assert_eq!(parse_routed_permission("creso-delegate:x:1"), None);
}

#[test]
fn clearing_a_subagents_prompt_respects_the_queue_and_the_chats_turn() {
    let mut chat = host::FakeSession::new(1, "chat", ProviderId::Claude);
    let routed = route_permission(&request("req"), 2, "Child");
    let ask = |chat: &mut host::FakeSession, prompts: Vec<PermissionRequest>| {
        chat.prompts = prompts;
        chat.run_state = AgentRunState::WaitingForApproval;
        clear_routed(chat, 2);
        chat.run_state
    };
    let states = [
        ask(&mut chat, vec![routed.clone(), request("own")]),
        ask(&mut chat, vec![routed.clone()]),
        {
            chat.turn_running = false;
            ask(&mut chat, vec![routed])
        },
    ];
    assert_eq!(
        states,
        [
            AgentRunState::WaitingForApproval,
            AgentRunState::Working,
            AgentRunState::Idle
        ]
    );
}
