use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use creso_agents::{
    AgentProfilesConfig, AgentRunState, ChatMessageRole, ProviderId, ScheduledWakeup, WakeupChange,
    WorkspaceChatStore,
};

use super::{StatusCounts, StoreLoadState, WorkspaceAgentRuntime};
use crate::agent_panel::AgentSessionState;

fn make_session(local_id: u64, chat_id: &str, cwd: &Path) -> AgentSessionState {
    let mut s = AgentSessionState::new(
        local_id,
        chat_id.to_owned(),
        cwd.to_path_buf(),
        ProviderId::Codex,
        None,
        None,
        String::from("#1"),
    );
    s.run_state = AgentRunState::Idle;
    s.hub_connected = false;
    s
}

#[test]
fn planned_messages_keep_the_timer_running_without_a_window() {
    let cwd = PathBuf::from("/nonexistent/creso-timer");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, true);
    let mut busy = make_session(1, "codex-1", &cwd);
    busy.run_state = AgentRunState::Working;
    rt.sessions.push(busy);
    // Live elapsed counters are only drawn in a window.
    assert!(!rt.needs_registry_timer());
    rt.attached_windows.insert(7);
    assert!(rt.needs_registry_timer());
    rt.attached_windows.clear();

    let mut planned = make_session(2, "codex-2", &cwd);
    planned.scheduled_prompts.enqueue(
        String::from("later"),
        Vec::new(),
        std::time::SystemTime::UNIX_EPOCH,
    );
    rt.sessions.push(planned);
    assert!(rt.needs_registry_timer());
}

#[test]
fn background_work_keeps_a_windowless_workspace_in_the_companion()
-> Result<(), Box<dyn std::error::Error>> {
    let cwd = PathBuf::from("/nonexistent/creso-background");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
    rt.sessions.push(make_session(1, "claude-1", &cwd));
    assert!(!rt.has_background_work(SystemTime::now()));
    assert!(!rt.shows_without_window(SystemTime::now()));

    let session = rt.sessions.first_mut().ok_or("missing session")?;
    session.background.apply_task(creso_agents::BackgroundTask {
        id: String::from("t1"),
        name: String::from("sleep 60"),
        kind: String::from("shell"),
        description: String::from("sleep 60"),
        can_stop: true,
        state: creso_agents::BackgroundTaskState::Running,
        output_file: None,
    });
    assert!(rt.has_background_work(SystemTime::now()));
    assert!(rt.shows_without_window(SystemTime::now()));
    // Switching away must not close the CLI that runs the task.
    assert!(!rt.should_evict(SystemTime::now()));

    let session = rt.sessions.first_mut().ok_or("missing session")?;
    session.background.apply_task(creso_agents::BackgroundTask {
        id: String::from("t1"),
        name: String::from("sleep 60"),
        kind: String::from("shell"),
        description: String::from("sleep 60"),
        can_stop: true,
        state: creso_agents::BackgroundTaskState::Completed,
        output_file: None,
    });
    assert!(!rt.has_background_work(SystemTime::now()));
    assert!(rt.should_evict(SystemTime::now()));
    Ok(())
}

#[test]
fn a_pending_wakeup_keeps_a_windowless_workspace_until_it_expires()
-> Result<(), Box<dyn std::error::Error>> {
    use creso_agents::{ScheduledWakeup, WAKEUP_GRACE, WakeupChange};
    use std::time::{Duration, SystemTime};

    let cwd = PathBuf::from("/nonexistent/creso-wakeup");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
    rt.load_state = StoreLoadState::Loaded;
    rt.sessions.push(make_session(1, "claude-1", &cwd));
    let now = SystemTime::now();
    assert_eq!(rt.wakeup_eviction_deadline(now), None);

    let at = now
        .checked_add(Duration::from_secs(300))
        .ok_or("time overflow")?;
    let session = rt.sessions.first_mut().ok_or("missing session")?;
    session
        .background
        .apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
            at,
            reason: String::from("check CI"),
        }));
    assert!(!rt.should_evict(SystemTime::now()));
    let expiry = at.checked_add(WAKEUP_GRACE).ok_or("time overflow")?;
    assert_eq!(rt.wakeup_eviction_deadline(now), Some(expiry));

    // An open window or a pin keeps the workspace anyway: no recheck needed.
    rt.attached_windows.insert(7);
    assert_eq!(rt.wakeup_eviction_deadline(now), None);
    rt.attached_windows.clear();
    rt.pinned_for_remote = true;
    assert_eq!(rt.wakeup_eviction_deadline(now), None);
    rt.pinned_for_remote = false;

    // Once the wake-up has expired, nothing keeps the workspace loaded.
    assert_eq!(rt.wakeup_eviction_deadline(expiry), None);
    let session = rt.sessions.first_mut().ok_or("missing session")?;
    session.background.apply_wakeup(WakeupChange::Cancelled);
    assert!(rt.should_evict(SystemTime::now()));
    Ok(())
}

#[test]
fn planned_messages_alone_keep_a_windowless_workspace_alive_and_listed()
-> Result<(), Box<dyn std::error::Error>> {
    let cwd = PathBuf::from("/nonexistent/creso-planned-only");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
    rt.load_state = StoreLoadState::Loaded;
    rt.sessions.push(make_session(1, "codex-1", &cwd));
    assert!(rt.should_evict(SystemTime::now()));
    assert!(!rt.needs_registry_timer());
    assert!(!rt.listed_in_companion(SystemTime::now()));

    let session = rt.sessions.first_mut().ok_or("missing session")?;
    let id = session.scheduled_prompts.enqueue(
        String::from("later"),
        Vec::new(),
        std::time::SystemTime::UNIX_EPOCH,
    );
    assert!(!session.is_unused());
    assert_eq!(session.to_stored_chat(true).queue.scheduled.len(), 1);
    assert!(rt.needs_registry_timer());
    assert!(!rt.should_evict(SystemTime::now()));
    assert!(rt.shows_without_window(SystemTime::now()));
    assert!(rt.listed_in_companion(SystemTime::now()));

    // A deleted folder drops out of the companion unless a window still shows it.
    rt.root_dir_exists = false;
    assert!(!rt.listed_in_companion(SystemTime::now()));
    rt.attached_windows.insert(3);
    assert!(rt.listed_in_companion(SystemTime::now()));
    rt.attached_windows.clear();
    rt.root_dir_exists = true;

    let store = tempfile::tempdir()?;
    rt.sessions
        .first_mut()
        .ok_or("session")?
        .scheduled_prompts
        .enqueue(
            String::from("second"),
            Vec::new(),
            std::time::SystemTime::UNIX_EPOCH,
        );
    assert!(rt.store_session(1));
    rt.chat_store
        .take_persist_snapshot()
        .save_to(store.path(), &cwd)?;
    for (cancel, remaining) in [(Some(id), 1), (None, 0)] {
        let checkpoint = rt.cancel_scheduled(1, cancel).ok_or("missing checkpoint")?;
        checkpoint.save_to(store.path(), &cwd)?;
        let recovered = WorkspaceChatStore::load_from(store.path(), &cwd);
        assert!(recovered.load_error().is_none());
        // Recovery omits an empty chat after its last scheduled prompt is cleared.
        assert_eq!(
            recovered
                .chats
                .iter()
                .map(|chat| chat.queue.scheduled.len())
                .sum::<usize>(),
            remaining
        );
    }
    assert!(!rt.needs_registry_timer());
    assert!(rt.should_evict(SystemTime::now()));
    assert!(!rt.listed_in_companion(SystemTime::now()));

    // A pinned project stays listed with or without planned messages.
    rt.pinned_for_remote = true;
    assert!(rt.listed_in_companion(SystemTime::now()));
    Ok(())
}

#[test]
fn should_evict_respects_pin_windows_and_active_work() {
    let cwd = PathBuf::from("/nonexistent/creso-evict");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
    assert!(rt.should_evict(SystemTime::now()));

    // Pinned keeps headless runtime alive.
    rt.pinned_for_remote = true;
    assert!(!rt.should_evict(SystemTime::now()));
    rt.pinned_for_remote = false;
    assert!(rt.should_evict(SystemTime::now()));

    // Open window keeps runtime alive.
    rt.attached_windows.insert(42);
    assert!(rt.is_window_open());
    assert!(!rt.should_evict(SystemTime::now()));
    rt.attached_windows.remove(&42);
    assert!(!rt.is_window_open());
    assert!(rt.should_evict(SystemTime::now()));

    // Active working turn keeps runtime alive even without window or pin.
    let mut s = make_session(1, "codex-1", &cwd);
    s.run_state = AgentRunState::Working;
    rt.sessions.push(s);
    assert!(!rt.should_evict(SystemTime::now()));

    // Rewinding also blocks eviction.
    if let Some(first) = rt.sessions.first_mut() {
        first.run_state = AgentRunState::Idle;
        first.rewinding = true;
    }
    assert!(!rt.should_evict(SystemTime::now()));

    // Once idle and not rewinding, eviction is allowed.
    if let Some(first) = rt.sessions.first_mut() {
        first.rewinding = false;
    }
    assert!(rt.should_evict(SystemTime::now()));
}

#[test]
fn hydrate_from_store_skips_already_live_chats_for_seamless_handover() {
    let cwd = PathBuf::from("/nonexistent/creso-handover");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, true);

    let mut live = make_session(10, "codex-live", &cwd);
    live.run_state = AgentRunState::Working;
    live.hub_connected = true;
    live.push_message(
        ChatMessageRole::User,
        String::from("hello"),
        Vec::new(),
        false,
    );
    let live_stored = live.to_stored_chat(false);
    rt.sessions.push(live);

    let mut stored_older = make_session(11, "codex-old", &cwd);
    stored_older.push_message(
        ChatMessageRole::User,
        String::from("old"),
        Vec::new(),
        false,
    );

    let mut store = WorkspaceChatStore::default();
    store.upsert(live_stored);
    store.upsert(stored_older.to_stored_chat(false));

    let mut next_dormant = 1_000_000_u64;
    rt.hydrate_from_store(store, || {
        let id = next_dormant;
        next_dormant += 1;
        id
    });

    assert_eq!(rt.load_state, StoreLoadState::Loaded);
    assert_eq!(rt.sessions.len(), 2);
    // Live session kept its live local_id and Working state without duplication.
    let kept_live = rt.session_by_chat_id("codex-live");
    assert!(kept_live.is_some_and(|s| s.local_id == 10 && s.run_state == AgentRunState::Working));
    // Stored-only session hydrated as dormant.
    let hydrated = rt.session_by_chat_id("codex-old");
    assert!(hydrated.is_some_and(|s| s.local_id == 1_000_000 && !s.hub_connected));
}

#[test]
fn flushing_live_chats_preserves_their_recorded_activity_order()
-> Result<(), Box<dyn std::error::Error>> {
    let project = tempfile::tempdir()?;
    let cwd = project.path();
    let store_dir = cwd.join("store");
    let mut runtime = WorkspaceAgentRuntime::new(cwd, true);
    let mut store = WorkspaceChatStore::default();

    for (local_id, chat_id, updated_at_secs) in [(1, "recent", 200), (2, "older", 100)] {
        let mut session = make_session(local_id, chat_id, cwd);
        session.push_message(
            ChatMessageRole::User,
            String::from("Hello"),
            Vec::new(),
            false,
        );
        let mut chat = session.to_stored_chat(false);
        chat.updated_at_secs = updated_at_secs;
        store.chats.push(chat);
    }

    let mut next_id = 100;
    runtime.hydrate_from_store(store, || {
        next_id += 1;
        next_id
    });
    let older = runtime
        .sessions
        .iter_mut()
        .find(|session| session.chat_id == "older")
        .ok_or("older chat missing")?;
    older.push_message(
        ChatMessageRole::Assistant,
        String::from("Saved reply"),
        Vec::new(),
        false,
    );

    assert!(runtime.flush_sessions_into_store());
    runtime.chat_store.save_to(&store_dir, cwd)?;
    let reloaded = WorkspaceChatStore::load_from(&store_dir, cwd);
    let activity: Vec<_> = reloaded
        .active_chats()
        .into_iter()
        .map(|chat| (chat.id.as_str(), chat.updated_at_secs, chat.messages.len()))
        .collect();
    assert_eq!(activity, [("recent", 200, 1), ("older", 100, 2)]);
    Ok(())
}

#[test]
fn parkable_session_ids_skips_busy_rewinding_and_except() {
    let cwd = PathBuf::from("/nonexistent/creso-park");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, true);

    let mut s1 = make_session(1, "c1", &cwd);
    s1.hub_connected = true;
    let mut s2 = make_session(2, "c2", &cwd);
    s2.hub_connected = true;
    s2.run_state = AgentRunState::Working;
    let mut s3 = make_session(3, "c3", &cwd);
    s3.hub_connected = true;
    s3.rewinding = true;
    let mut s4 = make_session(4, "c4", &cwd);
    s4.hub_connected = true;

    rt.sessions.extend([s1, s2, s3, s4]);
    assert_eq!(rt.parkable_session_ids(Some(1), SystemTime::now()), vec![4]);
    assert_eq!(rt.parkable_session_ids(None, SystemTime::now()), vec![1, 4]);
}

#[test]
fn new_chats_show_the_commands_their_provider_reported_last() {
    let cwd = PathBuf::from("/nonexistent/creso-commands");
    let mut runtime = WorkspaceAgentRuntime::new(&cwd, false);
    let compact: std::sync::Arc<[creso_agents::AgentCommand]> = [creso_agents::AgentCommand {
        name: String::from("compact"),
        description: String::new(),
        input_hint: None,
    }]
    .into();
    let mut reporting = make_session(1, "codex-1", &cwd);
    reporting.commands = Some(std::sync::Arc::clone(&compact));
    let waiting = make_session(2, "codex-2", &cwd);
    let mut other = make_session(3, "claude-1", &cwd);
    other.provider = ProviderId::Claude;
    let mut silent = make_session(4, "codex-3", &cwd);
    silent.commands = Some(std::sync::Arc::from([]));
    runtime.sessions = vec![reporting, waiting, other, silent];

    let names = |runtime: &WorkspaceAgentRuntime, index: usize| {
        runtime
            .sessions
            .get(index)
            .map_or(0, |s| runtime.session_commands(s).len())
    };
    assert_eq!(names(&runtime, 1), 0);
    runtime.remember_commands(1);
    assert_eq!(names(&runtime, 1), 1);
    assert_eq!(names(&runtime, 2), 0, "other providers keep their own list");
    assert_eq!(
        names(&runtime, 3),
        0,
        "a reported empty list wins over the cache"
    );
}

#[test]
fn reopening_resumes_only_queues_that_were_still_draining() {
    let cwd = PathBuf::from("/nonexistent/creso-queue-restore");
    let mut store = WorkspaceChatStore::default();
    for (chat_id, run_state) in [
        ("draining", AgentRunState::Working),
        ("paused", AgentRunState::Idle),
    ] {
        let mut session = make_session(1, chat_id, &cwd);
        session.run_state = run_state;
        session
            .prompt_queue
            .enqueue(format!("{chat_id} next"), Vec::new());
        store.upsert(session.to_stored_chat(false));
    }

    let mut rt = WorkspaceAgentRuntime::new(&cwd, true);
    let mut next_id = 100;
    rt.hydrate_from_store(store, || {
        next_id += 1;
        next_id
    });
    let ids: Vec<_> = rt.sessions.iter().map(|s| s.local_id).collect();
    let resumed = rt.sessions_resuming_queue(&ids);
    assert_eq!(rt.queued_prompt_count(), 2);

    let draining = rt.session_by_chat_id("draining");
    assert_eq!(
        resumed,
        draining.map(|s| s.local_id).into_iter().collect::<Vec<_>>()
    );
    assert!(draining.is_some_and(|s| s.prompt_queue.len() == 1));
    // The paused queue is restored but waits for the user.
    assert!(
        rt.session_by_chat_id("paused")
            .is_some_and(|s| s.prompt_queue.len() == 1)
    );
}

#[test]
fn new_chat_queue_survives_save_and_reload() -> Result<(), Box<dyn std::error::Error>> {
    let project = tempfile::tempdir()?;
    let cwd = project.path();
    let store_dir = cwd.join("store");
    let mut runtime = WorkspaceAgentRuntime::new(cwd, true);
    runtime.hydrate_from_store(WorkspaceChatStore::default(), || 1);
    let mut fresh = make_session(5, "claude-new", cwd);
    fresh.run_state = AgentRunState::Connecting;
    fresh.hub_connected = true;
    fresh
        .prompt_queue
        .enqueue(String::from("first"), Vec::new());
    fresh
        .prompt_queue
        .enqueue(String::from("second"), Vec::new());
    runtime.sessions.push(fresh);
    assert!(runtime.flush_sessions_into_store());
    runtime
        .chat_store
        .take_persist_snapshot()
        .save_to(&store_dir, cwd)?;

    let reloaded = WorkspaceChatStore::load_from(&store_dir, cwd);
    let mut reopened = WorkspaceAgentRuntime::new(cwd, true);
    let mut next = 100;
    reopened.hydrate_from_store(reloaded, || {
        next += 1;
        next
    });
    let ids: Vec<_> = reopened.sessions.iter().map(|s| s.local_id).collect();
    assert_eq!(reopened.sessions_resuming_queue(&ids).len(), 1);
    Ok(())
}

#[test]
fn planned_messages_survive_a_restart_and_restart_the_timer() {
    let cwd = PathBuf::from("/nonexistent/creso-planned-restore");
    let send_at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(9_001);
    let mut planned = make_session(1, "planned", &cwd);
    planned
        .scheduled_prompts
        .enqueue(String::from("later"), Vec::new(), send_at);
    assert!(planned.has_persistable_content());
    let mut store = WorkspaceChatStore::default();
    store.upsert(planned.to_stored_chat(false));

    let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
    rt.hydrate_from_store(store, || 100);
    let restored = rt.session_by_chat_id("planned");
    assert!(restored.is_some_and(|s| s.scheduled_prompts.next_send_at() == Some(send_at)));
    assert!(rt.needs_registry_timer());
}

#[test]
fn loading_numbers_chats_saved_without_an_open_time() {
    let cwd = PathBuf::from("/nonexistent/creso-open-order");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, true);
    let mut store = WorkspaceChatStore::default();
    for chat_id in ["recent", "stale"] {
        let mut chat = make_session(1, chat_id, &cwd).to_stored_chat(false);
        chat.opened_at_ms = 0;
        store.chats.push(chat);
    }

    let mut next_id = 0;
    let changed = rt.hydrate_from_store(store, || {
        next_id += 1;
        next_id
    });

    assert!(changed, "the new open times must be saved");
    let sessions: Vec<_> = rt
        .sessions
        .iter()
        .map(|session| (session.chat_id.as_str(), session.opened_at_ms))
        .collect();
    assert_eq!(sessions, [("stale", 1), ("recent", 2)]);
    let saved: Vec<_> = rt
        .chat_store
        .chats
        .iter()
        .map(|chat| (chat.id.as_str(), chat.opened_at_ms))
        .collect();
    assert_eq!(saved, [("recent", 2), ("stale", 1)]);
}

#[test]
fn status_counts_separate_background_work_from_idle_and_working() {
    let cwd = PathBuf::from("/nonexistent/creso-counts");
    let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
    let states = [
        (AgentRunState::Idle, false),
        (AgentRunState::Idle, true),
        (AgentRunState::Working, true),
        (AgentRunState::WaitingForApproval, false),
        (AgentRunState::Error, false),
    ];
    for (id, (state, wakes)) in (1..).zip(states) {
        let mut session = make_session(id, &format!("codex-{id}"), &cwd);
        session.run_state = state;
        if wakes {
            session
                .background
                .apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
                    at: SystemTime::now() + Duration::from_hours(1),
                    reason: String::new(),
                }));
        }
        rt.sessions.push(session);
    }
    assert_eq!(
        rt.status_counts(&AgentProfilesConfig::default(), SystemTime::now()),
        StatusCounts {
            working: 1,
            approvals: 1,
            background: 1,
        }
    );
}
