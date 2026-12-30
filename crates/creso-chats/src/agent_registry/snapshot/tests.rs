use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use creso_agents::{AgentProfilesConfig, ProviderId, UsageSnapshot};
use creso_remote::{ChatDetailDto, ChatSummaryDto, GitOverviewDto, PromptMentions, RemoteRunState};

use super::{build_workspace_snapshot, sort_active_chats_newest_first};
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::runtime::WorkspaceAgentRuntime;
use crate::testing::desk::Desk;

fn ctx<'a>(
    profiles: &'a AgentProfilesConfig,
    cli_statuses: &'a BTreeMap<ProviderId, creso_agents::CliStatus>,
) -> super::SwitchContext<'a> {
    super::SwitchContext {
        profiles,
        cli_statuses,
        api_key_stored: None,
        now: std::time::SystemTime::now(),
    }
}

fn dummy_chat(id: &str, updated_at_secs: u64) -> ChatDetailDto {
    ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: id.to_owned(),
            workspace_id: String::from("ws-1"),
            provider: ProviderId::Codex,
            provider_label: String::from("Codex"),
            profile_label: String::from("Default"),
            title: id.to_owned(),
            marked: false,
            selected_model: None,
            run_state: RemoteRunState::Idle,
            has_pending_permission: false,
            has_pending_plan: false,
            has_pending_setup: false,
            archived: false,
            message_count: 1,
            updated_at_secs,
            last_error: None,
            background_task_count: 0,
            background_wakeup: None,
            usage_limit_continue_at_secs: None,
        },
        messages: Vec::new(),
        models: Vec::new(),
        config_options: Vec::new(),
        pending_permission: None,
        pending_plan: None,
        rejection_reason_for: None,
        pending_setup: None,
        setup_answered: None,
        queued_prompts: Vec::new(),
        queue_items: Vec::new(),
        scheduled_items: Vec::new(),
        connecting_prompt_id: None,
        offers_steering: false,
        can_steer: false,
        background_tasks: Vec::new(),
        supports_images: None,
        approval_mode: None,
        switch: None,
        usage: UsageSnapshot::default(),
        usage_limits: Vec::new(),
    }
}

#[test]
fn active_chats_sort_most_recent_and_brand_new_first() {
    let sorted = sort_active_chats_newest_first(vec![
        (0, dummy_chat("oldest", 100)),
        (1, dummy_chat("recent", 500)),
        (2, dummy_chat("mid", 300)),
        (3, dummy_chat("brand-new", 0)),
    ]);
    let ids: Vec<&str> = sorted.iter().map(|c| c.summary.chat_id.as_str()).collect();
    assert_eq!(ids, vec!["brand-new", "recent", "mid", "oldest"]);
}

#[test]
fn active_chats_with_the_same_saved_time_keep_newest_creation_first() {
    let oldest = "codex-1700000000-20";
    let middle = "antigravity-1700000099-2";
    let newest = "codex-1700000099-10";
    let sorted = sort_active_chats_newest_first(vec![
        (0, dummy_chat(newest, 500)),
        (1, dummy_chat(middle, 500)),
        (2, dummy_chat(oldest, 500)),
    ]);
    let ids: Vec<_> = sorted
        .iter()
        .map(|chat| chat.summary.chat_id.as_str())
        .collect();
    assert_eq!(ids, vec![newest, middle, oldest]);
}

#[test]
fn snapshot_reflects_headless_pinned_and_cached_git_state() {
    let mut rt = WorkspaceAgentRuntime::new(Path::new("/nonexistent/alpha"), true);
    rt.git_cache = Some(GitOverviewDto {
        is_repo: true,
        branch: String::from("main"),
        detached: false,
        upstream: Some(String::from("origin/main")),
        ahead: 0,
        behind: 0,
        in_merge: false,
        in_rebase: false,
        staged: Vec::new(),
        unstaged: Vec::new(),
        untracked: Vec::new(),
        conflicted: Vec::new(),
    });

    let profiles = AgentProfilesConfig::default();
    let cli_statuses = BTreeMap::new();
    let snap = build_workspace_snapshot(&mut rt, ctx(&profiles, &cli_statuses), None);
    let overview = snap.overview;
    assert!(overview.is_some());
    if let Some(ov) = overview {
        assert_eq!(ov.name, "alpha");
        assert!(!ov.window_open);
        assert!(ov.pinned);
        assert_eq!(ov.git_branch.as_deref(), Some("main"));
    }

    // Second snapshot reuses the exact same `Arc` allocation for archived chats.
    let snap2 = build_workspace_snapshot(&mut rt, ctx(&profiles, &cli_statuses), None);
    assert!(std::sync::Arc::ptr_eq(
        &snap.archived_chats,
        &snap2.archived_chats
    ));
}

#[test]
fn remote_sync_fingerprint_is_stable_when_idle_and_changes_on_mutations() {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::Hasher;

    let fp = |rt: &WorkspaceAgentRuntime, profiles: &AgentProfilesConfig| {
        let mut h = DefaultHasher::new();
        super::hash_workspace_remote_state(rt, ctx(profiles, &BTreeMap::new()), None, &mut h);
        h.finish()
    };

    let mut rt = WorkspaceAgentRuntime::new(Path::new("/nonexistent/beta"), true);
    let profiles = AgentProfilesConfig::default();

    let idle_a = fp(&rt, &profiles);
    let idle_b = fp(&rt, &profiles);
    assert_eq!(idle_a, idle_b);

    rt.git_cache = Some(GitOverviewDto {
        is_repo: true,
        branch: String::from("feat/perf"),
        detached: false,
        upstream: None,
        ahead: 1,
        behind: 0,
        in_merge: false,
        in_rebase: false,
        staged: Vec::new(),
        unstaged: Vec::new(),
        untracked: Vec::new(),
        conflicted: Vec::new(),
    });
    let after_git = fp(&rt, &profiles);
    assert_ne!(idle_a, after_git);
}

#[test]
fn snapshot_shares_arc_messages_and_fingerprint_tracks_streaming_tail() {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::Hasher;
    use std::sync::Arc;

    use creso_agents::ChatMessageRole;

    let cwd = Path::new("/nonexistent/gamma");
    let mut rt = WorkspaceAgentRuntime::new(cwd, true);
    let mut session = crate::agent_panel::AgentSessionState::new(
        1,
        String::from("codex-1"),
        cwd.to_path_buf(),
        ProviderId::Codex,
        None,
        None,
        String::from("#1"),
    );
    session.push_message(
        ChatMessageRole::Assistant,
        String::from("initial text"),
        Vec::new(),
        true,
    );
    rt.sessions.push(session);

    let profiles = AgentProfilesConfig::default();
    let snap = build_workspace_snapshot(&mut rt, ctx(&profiles, &BTreeMap::new()), None);
    let session_msg = rt
        .sessions
        .first()
        .and_then(|s| s.messages.first())
        .map(Arc::clone);
    let dto_msg = snap
        .active_chats
        .first()
        .and_then(|c| c.messages.first())
        .map(Arc::clone);
    assert!(
        matches!((session_msg, dto_msg), (Some(a), Some(b)) if Arc::ptr_eq(&a, &b)),
        "active chat snapshot should share Arc<ChatMessage> without deep cloning"
    );

    let fp = |rt: &WorkspaceAgentRuntime| {
        let mut h = DefaultHasher::new();
        super::hash_workspace_remote_state(rt, ctx(&profiles, &BTreeMap::new()), None, &mut h);
        h.finish()
    };
    let before = fp(&rt);
    if let Some(session) = rt.sessions.first_mut()
        && let Some(msg) = session.messages.last_mut()
    {
        Arc::make_mut(msg).text.push_str(" + streamed delta");
    }
    let after = fp(&rt);
    assert_ne!(before, after);

    // Limits read after the turn reach the phone on their own.
    if let Some(session) = rt.sessions.first_mut() {
        session.usage.quota_windows = vec![creso_agents::UsageWindow {
            label: String::from("5h Window"),
            used_percent: 91.0,
            reset_at: None,
        }];
    }
    assert_ne!(after, fp(&rt));
}

#[test]
fn snapshot_exposes_usage_limit_continue_and_suppresses_error_count() {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::Hasher;
    use std::time::{Duration, UNIX_EPOCH};

    use creso_agents::{AgentRunState, PendingUsageLimitContinue, ResetTimeSource};

    let cwd = Path::new("/nonexistent/usage-limit");
    let mut rt = WorkspaceAgentRuntime::new(cwd, true);
    let mut session = crate::agent_panel::AgentSessionState::new(
        1,
        String::from("claude-1"),
        cwd.to_path_buf(),
        ProviderId::Claude,
        None,
        None,
        String::from("#1"),
    );
    session.run_state = AgentRunState::Error;
    session.last_error = Some(crate::words::ChatError::Message(String::from(
        "You've hit your usage limit.",
    )));
    rt.sessions.push(session);

    let profiles = AgentProfilesConfig::default();
    let fp = |rt: &WorkspaceAgentRuntime| {
        let mut h = DefaultHasher::new();
        super::hash_workspace_remote_state(rt, ctx(&profiles, &BTreeMap::new()), None, &mut h);
        h.finish()
    };

    let before_fp = fp(&rt);
    let snap_err = build_workspace_snapshot(&mut rt, ctx(&profiles, &BTreeMap::new()), None);
    assert_eq!(snap_err.overview.as_ref().map(|o| o.error_count), Some(1));
    assert_eq!(
        snap_err
            .active_chats
            .first()
            .and_then(|c| c.summary.usage_limit_continue_at_secs),
        None
    );

    if let Some(s) = rt.sessions.first_mut() {
        s.usage_limit_continue = Some(PendingUsageLimitContinue {
            send_at: UNIX_EPOCH + Duration::from_secs(1_800_000_030),
            source: ResetTimeSource::MessageText,
        });
    }
    assert_ne!(before_fp, fp(&rt));
    let snap_wait = build_workspace_snapshot(&mut rt, ctx(&profiles, &BTreeMap::new()), None);
    assert_eq!(snap_wait.overview.as_ref().map(|o| o.error_count), Some(0));
    assert_eq!(
        snap_wait
            .active_chats
            .first()
            .and_then(|c| c.summary.usage_limit_continue_at_secs),
        Some(1_800_000_030)
    );
}

/// Only an editor tells its Git state again by itself.
#[test]
fn a_turn_in_a_terminal_refreshes_the_git_state_a_phone_asked_for() -> Result<(), Box<dyn Error>> {
    for asked in [true, false] {
        let desk = Desk::new()?;
        desk.connect()?;
        let old = GitOverviewDto {
            is_repo: true,
            branch: String::from("old"),
            detached: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            in_merge: false,
            in_rebase: false,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
        };
        desk.host.update(|cx| {
            cx.update_global::<AgentRegistry, _>(|registry, _| {
                let project = registry.workspaces.get_mut(&desk.project);
                let project = project.ok_or("no project")?;
                assert!(project.is_window_open());
                project.git_cache = asked.then_some(old);
                Ok::<_, &str>(())
            })
        })?;
        let sent = desk.send("hello", PromptMentions::default())?;
        assert!(sent.is_ok(), "{sent:?}");
        desk.end_turn()?;
        let git = desk.host.update(|cx| {
            let project = cx.global::<AgentRegistry>().workspace(&desk.project);
            project.and_then(|project| project.git_cache.clone())
        });
        // The folder is no repository.
        assert_eq!(git.map(|git| git.is_repo), asked.then_some(false));
    }
    Ok(())
}
