use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::protocol::{WorkspaceOverviewDto, WorkspaceSnapshot};

use super::RemoteBridge;

#[test]
fn identical_workspace_sync_emits_no_redundant_events() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    bridge.increment_clients();
    let mut rx = bridge.subscribe_events();

    let mut snap = BTreeMap::new();
    snap.insert(
        String::from("w-1"),
        WorkspaceSnapshot {
            overview: Some(WorkspaceOverviewDto {
                id: String::from("w-1"),
                name: String::from("cresoedit"),
                path: String::from("/tmp/cresoedit"),
                active_chat_count: 0,
                archived_chat_count: 0,
                working_count: 0,
                approval_count: 0,
                error_count: 0,
                git_branch: Some(String::from("main")),
                git_dirty_count: 0,
                window_open: true,
                pinned: false,
            }),
            root_path: PathBuf::from("/tmp/cresoedit"),
            active_chats: Vec::new(),
            archived_chats: std::sync::Arc::default(),
            git: None,
            providers: Vec::new(),
        },
    );

    // First sync emits WorkspacesUpdated.
    bridge.sync_workspaces(snap.clone());
    assert!(rx.try_recv().is_ok());

    // Second identical sync must emit nothing so clients don't lose scroll position.
    bridge.sync_workspaces(snap);
    assert!(rx.try_recv().is_err());

    bridge.clear_workspaces();
    assert_eq!(bridge.list_workspaces().len(), 0);
    assert!(!bridge.has_paired_devices());
    Ok(())
}

#[test]
fn chat_details_equal_short_circuits_shared_arcs_and_detects_changes() {
    use std::sync::Arc;

    use creso_agents::{ChatMessage, ChatMessageRole, ProviderId, UsageSnapshot};

    use crate::protocol::{ChatDetailDto, ChatSummaryDto, RemoteRunState};

    let shared_msg = Arc::new(ChatMessage {
        id: 1,
        role: ChatMessageRole::Assistant,
        text: String::from("hello"),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
    });
    let base = ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: String::from("c-1"),
            workspace_id: String::from("w-1"),
            provider: ProviderId::Codex,
            provider_label: String::from("Codex"),
            profile_label: String::from("Default"),
            title: String::from("#1"),
            marked: false,
            selected_model: None,
            run_state: RemoteRunState::Idle,
            has_pending_permission: false,
            has_pending_plan: false,
            archived: false,
            message_count: 1,
            updated_at_secs: 10,
            last_error: None,
            background_task_count: 0,
            background_wakeup: None,
            usage_limit_continue_at_secs: None,
        },
        messages: vec![Arc::clone(&shared_msg)],
        models: Vec::new(),
        config_options: Vec::new(),
        pending_permission: None,
        pending_plan: None,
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
    };
    let identical = base.clone();
    assert!(super::chat_details_equal(&base, &identical));

    let mut modified = base.clone();
    modified.messages = vec![Arc::new(ChatMessage {
        text: String::from("hello world"),
        ..(*shared_msg).clone()
    })];
    assert!(!super::chat_details_equal(&base, &modified));

    let connecting = ChatDetailDto {
        connecting_prompt_id: Some(1),
        ..base.clone()
    };
    assert!(!super::chat_details_equal(&base, &connecting));

    let offers = ChatDetailDto {
        offers_steering: true,
        ..base.clone()
    };
    assert!(!super::chat_details_equal(&base, &offers));
    let steerable = ChatDetailDto {
        can_steer: true,
        ..offers.clone()
    };
    assert!(!super::chat_details_equal(&offers, &steerable));

    let background = ChatDetailDto {
        background_tasks: vec![crate::BackgroundTaskDto {
            id: String::from("t1"),
            name: String::from("sleep 60"),
            kind: String::from("shell"),
            description: String::from("sleep 60"),
            label: String::from("Shell · sleep 60"),
            can_stop: true,
            state: crate::BackgroundTaskStateDto::Running,
        }],
        ..base.clone()
    };
    assert!(!super::chat_details_equal(&base, &background));

    let switched = ChatDetailDto {
        switch: Some(crate::ChatSwitchOptionsDto {
            can_switch: true,
            ..crate::ChatSwitchOptionsDto::default()
        }),
        ..base.clone()
    };
    assert!(!super::chat_details_equal(&base, &switched));
}

fn notification_chat(run_state: crate::protocol::RemoteRunState) -> crate::protocol::ChatDetailDto {
    use creso_agents::{ProviderId, UsageSnapshot};

    use crate::protocol::{ChatDetailDto, ChatSummaryDto};

    ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: String::from("c-1"),
            workspace_id: String::from("w-1"),
            provider: ProviderId::Codex,
            provider_label: String::from("Codex"),
            profile_label: String::from("Default"),
            title: String::from("#1"),
            marked: false,
            selected_model: None,
            run_state,
            has_pending_permission: false,
            has_pending_plan: false,
            archived: false,
            message_count: 1,
            updated_at_secs: 10,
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

fn hint_kind(
    prev: &crate::protocol::ChatDetailDto,
    next: &crate::protocol::ChatDetailDto,
) -> Option<(String, String)> {
    match super::build_notification_hint("w-1", "cresoedit", Some(prev), next) {
        Some(crate::protocol::ServerEvent::NotificationHint { kind, message, .. }) => {
            Some((kind, message))
        }
        _ => None,
    }
}

#[test]
fn turn_end_with_background_tasks_sends_no_finished_hint() {
    use crate::protocol::RemoteRunState;

    let working = notification_chat(RemoteRunState::Working);
    let mut idle = notification_chat(RemoteRunState::Idle);
    idle.summary.background_task_count = 2;
    assert_eq!(hint_kind(&working, &idle), None);
}

#[test]
fn turn_end_with_pending_wakeup_sends_no_finished_hint() {
    use crate::protocol::{BackgroundWakeupDto, RemoteRunState};

    let working = notification_chat(RemoteRunState::Working);
    let mut idle = notification_chat(RemoteRunState::Idle);
    idle.summary.background_wakeup = Some(BackgroundWakeupDto {
        at_secs: 100,
        reason: String::from("check the build"),
    });
    assert_eq!(hint_kind(&working, &idle), None);
}

#[test]
fn turn_end_without_background_work_sends_finished_hint() {
    use crate::protocol::RemoteRunState;

    let working = notification_chat(RemoteRunState::Working);
    let idle = notification_chat(RemoteRunState::Idle);
    assert_eq!(
        hint_kind(&working, &idle),
        Some((
            String::from("turn_completed"),
            String::from("Agent finished turn")
        ))
    );
}

#[test]
fn error_hint_still_fires_with_background_work() {
    use crate::protocol::RemoteRunState;

    let working = notification_chat(RemoteRunState::Working);
    let mut failed = notification_chat(RemoteRunState::Error);
    failed.summary.background_task_count = 1;
    failed.summary.last_error = Some(String::from("boom"));
    assert_eq!(
        hint_kind(&working, &failed),
        Some((String::from("error"), String::from("boom")))
    );
}
