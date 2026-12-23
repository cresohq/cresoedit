use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use creso_agents::creso_mcp::delegation::{DelegationOutcome, DelegationStatus, ResolvedTarget};
use creso_agents::{
    ChatMessage, ChatMessageRole, McpCall, PermissionOption, PermissionOptionKind,
    PermissionRequest, ProviderId, SubagentState, SubagentStatus, ToolCallEntry, ToolCallInfo,
    ToolCallStatus, group_tool_calls, place_in_launch_message, subagent_status,
};

use super::{
    DelegationBook, LAUNCH_PREFIX, RunEntry, child_result, claim_parent_call,
    delegation_restart_due, finish_launch, is_routed_from, launch_info, mirror_call, outcome,
    parse_routed_permission, route_permission, settle_interrupted_runs, synthetic_launch,
};
use crate::agent_panel::AgentSessionState;

fn target() -> ResolvedTarget {
    ResolvedTarget {
        id: String::from("codex@gpt-5"),
        provider: ProviderId::Codex,
        profile: None,
        model: Some(String::from("gpt-5")),
        roles: vec![String::from("review")],
    }
}

fn message(
    id: u64,
    role: ChatMessageRole,
    text: &str,
    calls: Vec<ToolCallInfo>,
) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: calls,
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
    })
}

fn delegate_call(id: &str, arguments: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: id.to_owned(),
        name: String::from("mcp__cresoedit__delegate_task"),
        status,
        mcp: Some(McpCall {
            server: String::from("cresoedit"),
            tool: String::from("delegate_task"),
            arguments: Some(arguments.to_owned()),
            result: None,
        }),
        ..ToolCallInfo::default()
    }
}

pub(in crate::agent_registry::delegation) fn entry(
    run_id: u64,
    child: u64,
    chat: &str,
    launch: &str,
) -> RunEntry {
    RunEntry {
        run_id,
        child,
        project: PathBuf::from("/repo"),
        parent_chat_id: chat.to_owned(),
        launch_call_id: launch.to_owned(),
        target: target(),
        reply: None,
        started: std::time::Instant::now(),
        read_only: false,
        background: true,
        role: None,
        first_message: 0,
        initial_cost: 0.0,
        initial_tokens: 0,
        fallback: super::RunFallback::default(),
    }
}

#[test]
fn account_hint_changes_allow_follow_ups_but_account_switches_do_not()
-> Result<(), Box<dyn std::error::Error>> {
    let mut before = target();
    before.profile = creso_agents::AgentProfilesConfig::default()
        .active_profile(ProviderId::Codex)
        .cloned();
    let mut after = before.clone();
    let profile = after.profile.as_mut().ok_or("missing default profile")?;
    profile.account_hint = Some("refreshed".into());
    profile.label = "Renamed".into();
    assert!(super::same_account(&before, &after));
    after.profile.as_mut().ok_or("missing profile")?.id = "another".into();
    assert!(!super::same_account(&before, &after));
    Ok(())
}

#[test]
fn book_enforces_parallel_limit_and_finds_runs() {
    let mut book = DelegationBook::default();
    assert!(book.can_start(1));
    let first = book.next_run_id();
    book.insert(entry(first, 10, "chat-a", "call-1"));
    assert!(!book.can_start(1));
    assert!(book.can_start(2));
    let second = book.next_run_id();
    assert_ne!(first, second);
    book.insert(entry(second, 11, "chat-a", "call-2"));

    assert_eq!(book.run_of_child(11).map(|run| run.run_id), Some(second));
    assert_eq!(
        book.runs_of_chat(Path::new("/repo"), "chat-a"),
        vec![first, second]
    );
    assert_eq!(
        book.runs_of_chat(Path::new("/other"), "chat-a"),
        Vec::<u64>::new()
    );
    assert_eq!(
        book.run_of_launch(Path::new("/repo"), "chat-a", "call-2"),
        Some(second)
    );
    assert!(book.take(first).is_some());
    // A second end of the same run (timeout after completion) does nothing.
    assert!(book.take(first).is_none());
    assert_eq!(book.running(), 1);
}

#[test]
fn the_delegating_call_becomes_the_block() {
    let info = launch_info("Codex · gpt-5", "Review", "Review the parser changes");
    let mut messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![
            delegate_call("a", r#"{"task":"Something else"}"#, ToolCallStatus::Running),
            delegate_call(
                "b",
                r#"{"task":"Review the parser changes"}"#,
                ToolCallStatus::Running,
            ),
            delegate_call("c", r#"{"task":"Done before"}"#, ToolCallStatus::Completed),
        ],
    )];
    assert_eq!(
        claim_parent_call(&mut messages, &info, "Review the parser changes").as_deref(),
        Some("b")
    );
    // The next run takes the newest unclaimed running call.
    let other = launch_info("Cursor", "Other", "Unrelated task");
    assert_eq!(
        claim_parent_call(&mut messages, &other, "Unrelated task").as_deref(),
        Some("a")
    );
    assert_eq!(claim_parent_call(&mut messages, &other, "x"), None);
    let claimed = messages
        .first()
        .and_then(|m| m.tool_calls.get(1))
        .and_then(|call| call.subagent.clone());
    assert_eq!(
        claimed.and_then(|info| info.agent),
        Some(String::from("Codex · gpt-5"))
    );
}

#[test]
fn subagent_calls_nest_into_the_block() -> Result<(), String> {
    let info = launch_info("Codex · gpt-5", "Review", "Review");
    let launch = synthetic_launch(7, info);
    assert_eq!(launch.call_id, format!("{LAUNCH_PREFIX}7"));
    let mut messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![launch.clone()],
    )];

    let child_call = ToolCallInfo {
        call_id: String::from("t1"),
        name: String::from("read"),
        status: ToolCallStatus::Running,
        ..ToolCallInfo::default()
    };
    let mirrored = mirror_call(&child_call, &launch.call_id);
    assert_eq!(mirrored.call_id, format!("{}/t1", launch.call_id));
    assert_eq!(
        mirrored.parent_call_id.as_deref(),
        Some(launch.call_id.as_str())
    );
    assert!(place_in_launch_message(&mut messages, mirrored).is_none());
    // A later update of the same call merges instead of adding a row.
    let done = ToolCallInfo {
        status: ToolCallStatus::Completed,
        ..child_call
    };
    assert!(place_in_launch_message(&mut messages, mirror_call(&done, &launch.call_id)).is_none());

    let calls = messages
        .first()
        .map_or_else(Vec::new, |m| m.tool_calls.clone());
    let entries = group_tool_calls(&calls);
    assert_eq!(entries.len(), 1);
    let Some(ToolCallEntry::Subagent {
        launch, children, ..
    }) = entries.first()
    else {
        return Err(String::from("expected a subagent block"));
    };
    assert_eq!(children.len(), 1);
    assert_eq!(
        children.first().map(|(_, call)| call.status),
        Some(ToolCallStatus::Completed)
    );
    assert_eq!(subagent_status(launch, children), SubagentStatus::Running);
    Ok(())
}

#[test]
fn nested_parent_ids_keep_their_prefix() {
    let inner = ToolCallInfo {
        call_id: String::from("t2"),
        parent_call_id: Some(String::from("t1")),
        ..ToolCallInfo::default()
    };
    assert_eq!(
        mirror_call(&inner, "L").parent_call_id.as_deref(),
        Some("L/t1")
    );
}

#[test]
fn permissions_are_labeled_and_routed_back() {
    let request = PermissionRequest {
        request_id: String::from("req:42"),
        title: String::from("Run cargo test"),
        detail: String::new(),
        tool_name: None,
        command: Some(String::from("cargo test")),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![PermissionOption {
            option_id: String::from("allow"),
            label: String::from("Allow"),
            kind: PermissionOptionKind::AllowOnce,
        }],
    };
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
fn follow_up_keeps_the_first_answer_and_reopens_the_same_card() {
    let launch = synthetic_launch(42, launch_info("Codex", "Check", "Task"));
    let id = launch.call_id.clone();
    let mut messages = vec![message(1, ChatMessageRole::Assistant, "", vec![launch])];
    let answer = |text: &str| {
        outcome(
            &target(),
            DelegationStatus::Completed,
            (Some(text.to_owned()), Vec::new()),
            None,
        )
    };
    finish_launch(&mut messages, &id, &answer("First"));
    super::resume_launch(&mut messages, &id, "Why?");
    let info = |ms: &[Arc<ChatMessage>]| {
        ms.first()
            .and_then(|m| m.tool_calls.first())
            .and_then(|c| c.subagent.clone())
    };
    assert_eq!(
        info(&messages).and_then(|i| i.state),
        Some(SubagentState::Running)
    );
    finish_launch(&mut messages, &id, &answer("Second"));
    assert_eq!(
        info(&messages).and_then(|i| i.answer).as_deref(),
        Some("First\n\nFollow-up\nWhy?\n\nSecond")
    );
}

#[test]
fn finished_runs_update_their_block() {
    let cases = [
        (
            DelegationStatus::Completed,
            SubagentState::Completed,
            ToolCallStatus::Completed,
        ),
        (
            DelegationStatus::Failed,
            SubagentState::Failed,
            ToolCallStatus::Failed,
        ),
        (
            DelegationStatus::TimedOut,
            SubagentState::Failed,
            ToolCallStatus::Failed,
        ),
        (
            DelegationStatus::Cancelled,
            SubagentState::Stopped,
            ToolCallStatus::Failed,
        ),
    ];
    for (status, state, call_status) in cases {
        let launch = synthetic_launch(1, launch_info("Cursor", "T", "Task"));
        let id = launch.call_id.clone();
        let running_child = mirror_call(
            &ToolCallInfo {
                call_id: String::from("x"),
                status: ToolCallStatus::Running,
                ..ToolCallInfo::default()
            },
            &id,
        );
        let mut messages = vec![message(
            1,
            ChatMessageRole::Assistant,
            "",
            vec![launch, running_child],
        )];
        let result = outcome(
            &target(),
            status,
            (Some(String::from("answer")), Vec::new()),
            (status != DelegationStatus::Completed).then(|| String::from("why")),
        );
        finish_launch(&mut messages, &id, &result);
        let calls = messages
            .first()
            .map_or_else(Vec::new, |m| m.tool_calls.clone());
        let block = calls.first();
        assert_eq!(
            block
                .and_then(|c| c.subagent.as_ref())
                .and_then(|i| i.state),
            Some(state)
        );
        assert_eq!(block.map(|c| c.status), Some(call_status));
        assert_eq!(
            block
                .and_then(|c| c.subagent.as_ref())
                .and_then(|i| i.answer.as_deref()),
            Some("answer")
        );
        assert_eq!(calls.get(1).map(|c| c.status), Some(ToolCallStatus::Failed));
    }
}

#[test]
fn a_claimed_call_keeps_the_agents_own_status() {
    let mut messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![delegate_call("own", "{}", ToolCallStatus::Running)],
    )];
    let info = launch_info("Cursor", "T", "Task");
    let id = claim_parent_call(&mut messages, &info, "Task").unwrap_or_default();
    let failed = DelegationOutcome::rejected("limit");
    finish_launch(&mut messages, &id, &failed);
    let call = messages.first().and_then(|m| m.tool_calls.first()).cloned();
    assert_eq!(
        call.as_ref().map(|c| c.status),
        Some(ToolCallStatus::Running)
    );
    assert_eq!(
        call.and_then(|c| c.subagent).and_then(|i| i.answer),
        Some(String::from("limit"))
    );
}

#[test]
fn child_result_reads_answer_and_changed_files() {
    let edit = ToolCallInfo {
        call_id: String::from("e"),
        name: String::from("edit"),
        status: ToolCallStatus::Completed,
        touched_files: vec![PathBuf::from("/repo/src/lib.rs")],
        ..ToolCallInfo::default()
    };
    let messages = vec![
        message(1, ChatMessageRole::User, "task", Vec::new()),
        message(2, ChatMessageRole::Assistant, "  Fixed it.  ", vec![edit]),
    ];
    let (answer, files) = child_result(&messages, Path::new("/repo"));
    assert_eq!(answer.as_deref(), Some("Fixed it."));
    assert_eq!(
        files,
        vec![format!("src{}lib.rs", std::path::MAIN_SEPARATOR)]
    );
    assert_eq!(child_result(&[], Path::new("/repo")), (None, Vec::new()));
}

#[test]
fn replies_reach_the_waiting_call() {
    let (tx, rx) = mpsc::sync_channel(1);
    let mut run = entry(1, 2, "chat", "call");
    run.reply = Some(tx);
    let result = outcome(
        &target(),
        DelegationStatus::Completed,
        (None, Vec::new()),
        None,
    );
    DelegationBook::default().complete(run, result.clone(), true, &|_| Vec::new());
    assert_eq!(rx.try_recv().ok(), Some(Ok(result.to_json())));
}

#[test]
fn runs_without_their_chat_or_subagent_are_orphans() {
    let mut book = DelegationBook::default();
    book.insert(entry(1, 10, "chat-a", "call-1"));
    book.insert(entry(2, 11, "chat-b", "call-2"));
    book.insert(entry(3, 12, "chat-a", "call-3"));
    // chat-b was closed; subagent 12 is gone.
    let live = |chat: &str, child: u64| chat == "chat-a" && child != 12;
    assert_eq!(book.orphaned_runs(Path::new("/repo"), live), vec![2, 3]);
    assert_eq!(
        book.orphaned_runs(Path::new("/other"), |_, _| false),
        Vec::<u64>::new()
    );
}

#[test]
fn runs_saved_while_going_on_end_as_stopped() {
    let running = synthetic_launch(4, launch_info("Codex", "Review", "Check the diff"));
    let inner = ToolCallInfo {
        call_id: format!("{}/t1", running.call_id),
        status: ToolCallStatus::Running,
        ..ToolCallInfo::default()
    };
    let native = ToolCallInfo {
        call_id: String::from("task-1"),
        subagent: Some(creso_agents::SubagentInfo {
            state: Some(SubagentState::Running),
            ..creso_agents::SubagentInfo::default()
        }),
        ..ToolCallInfo::default()
    };
    let messages = vec![message(
        1,
        ChatMessageRole::Assistant,
        "",
        vec![running, inner, native],
    )];
    let settled = settle_interrupted_runs(messages);
    let calls = settled
        .first()
        .map_or_else(Vec::new, |m| m.tool_calls.clone());
    let states: Vec<_> = calls
        .iter()
        .map(|call| {
            (
                call.status,
                call.subagent.as_ref().and_then(|info| info.state),
            )
        })
        .collect();
    assert_eq!(
        states,
        vec![
            (ToolCallStatus::Failed, Some(SubagentState::Stopped)),
            (ToolCallStatus::Failed, None),
            // A provider's own subagent is not CresoEdit's to end.
            (ToolCallStatus::Pending, Some(SubagentState::Running)),
        ]
    );
}

#[test]
fn a_changed_delegation_choice_reconnects_only_an_idle_chat() {
    let mut session = AgentSessionState::new(
        1,
        String::from("chat"),
        PathBuf::from("/repo"),
        ProviderId::Codex,
        None,
        None,
        String::from("New chat"),
    );
    session.hub_connected = true;
    session.run_state = creso_agents::AgentRunState::Idle;
    session.remote_session_id = Some(String::from("thread-1"));
    assert!(!delegation_restart_due(&session, true));
    session.delegation.enabled = true;
    assert!(delegation_restart_due(&session, true));
    // Delegation off in Settings: the chat wants no tools, as it started.
    assert!(!delegation_restart_due(&session, false));
    session.run_state = creso_agents::AgentRunState::Working;
    assert!(!delegation_restart_due(&session, true));
    session.run_state = creso_agents::AgentRunState::Idle;
    session.mcp.delegate_wanted = true;
    assert!(!delegation_restart_due(&session, true));
}

#[test]
fn a_moved_custom_server_ends_follow_ups() -> Result<(), Box<dyn std::error::Error>> {
    let mut profiles = creso_agents::AgentProfilesConfig::default();
    let id = profiles.save_custom_server(None, "Workstation", "10.0.0.5:8000")?;
    let on_server = |profiles: &creso_agents::AgentProfilesConfig| {
        let profile_id = creso_agents::custom_server_profile_id(ProviderId::Codex, &id);
        let mut target = target();
        target.profile = profiles.profile_by_id(&profile_id).cloned();
        target
    };
    let before = on_server(&profiles);
    assert!(before.profile.is_some());
    profiles.save_custom_server(Some(&id), "Renamed", "10.0.0.5:8000")?;
    assert!(super::same_account(&before, &on_server(&profiles)));
    profiles.save_custom_server(Some(&id), "Renamed", "10.0.0.6:8000")?;
    assert!(!super::same_account(&before, &on_server(&profiles)));
    Ok(())
}
