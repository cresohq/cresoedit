//! Chats the tests of several modules start from.

use std::collections::BTreeMap;

use creso_agents::{ProviderId, UsageSnapshot};

use crate::{ChatDetailDto, ChatSummaryDto, RemoteBridge, RemoteRunState, WorkspaceSnapshot};

/// The idle, empty Codex chat `chat-1` of the workspace `ws-1`.
pub(crate) fn empty_chat() -> ChatDetailDto {
    ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: String::from("chat-1"),
            workspace_id: String::from("ws-1"),
            provider: ProviderId::Codex,
            provider_label: String::from("Codex"),
            profile_label: String::from("Default"),
            title: String::from("#1"),
            marked: false,
            selected_model: None,
            run_state: RemoteRunState::Idle,
            has_pending_permission: false,
            has_pending_plan: false,
            has_pending_setup: false,
            archived: false,
            message_count: 0,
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

/// Makes `chat` the only chat of its workspace.
pub(crate) fn show_chat(bridge: &RemoteBridge, chat: ChatDetailDto) {
    bridge.sync_workspaces(BTreeMap::from([(
        chat.summary.workspace_id.clone(),
        WorkspaceSnapshot {
            active_chats: vec![chat],
            ..WorkspaceSnapshot::default()
        },
    )]));
}
