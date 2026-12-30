use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{DelegationBook, RunEntry, child_result, outcome};
use crate::creso_mcp::delegation::{DelegationStatus, ResolvedTarget};
use crate::{ChatMessage, ChatMessageRole, ProviderId, ToolCallInfo, ToolCallStatus};

pub(in crate::delegation) fn target() -> ResolvedTarget {
    ResolvedTarget {
        id: String::from("codex@gpt-5"),
        provider: ProviderId::Codex,
        profile: None,
        model: Some(String::from("gpt-5")),
        roles: vec![String::from("review")],
        effort: None,
    }
}

pub(in crate::delegation) fn message(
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
        answer_start: None,
    })
}

pub(in crate::delegation) fn entry(run_id: u64, child: u64, chat: &str, launch: &str) -> RunEntry {
    RunEntry {
        run_id,
        child,
        project: PathBuf::from("/repo"),
        parent_chat_id: chat.to_owned(),
        launch_call_id: launch.to_owned(),
        target: target(),
        reply: None,
        started: Instant::now(),
        limit: Duration::from_mins(15),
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
    before.profile = crate::AgentProfilesConfig::default()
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
    let (tx, rx) = async_channel::bounded(1);
    let mut run = entry(1, 2, "chat", "call");
    run.reply = Some(tx);
    let result = outcome(
        &target(),
        DelegationStatus::Completed,
        (None, Vec::new()),
        None,
    );
    DelegationBook::default().complete(run, result.clone(), true, Instant::now(), &|_| Vec::new());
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
fn a_moved_custom_server_ends_follow_ups() -> Result<(), Box<dyn std::error::Error>> {
    let mut profiles = crate::AgentProfilesConfig::default();
    let id = profiles.save_custom_server(None, "Workstation", "10.0.0.5:8000")?;
    let on_server = |profiles: &crate::AgentProfilesConfig| {
        let profile_id = crate::custom_server_profile_id(ProviderId::Codex, &id);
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
