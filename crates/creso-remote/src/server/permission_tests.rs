//! A paired phone changes a Claude chat's permissions only through its permission control, and
//! raising them above the workspace's approval mode needs "Allow remote approvals".

use creso_agents::{ApprovalMode, ProviderId, UsageSnapshot};

use super::permission_change_denied;
use crate::{ChatDetailDto, ChatSummaryDto, RemoteBridge, RemoteRunState, SetConfigOptionRequest};

fn chat(provider: ProviderId, approval_mode: Option<ApprovalMode>) -> ChatDetailDto {
    ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: String::from("chat-1"),
            workspace_id: String::from("ws-1"),
            provider,
            provider_label: String::new(),
            profile_label: String::new(),
            title: String::new(),
            marked: false,
            selected_model: None,
            run_state: RemoteRunState::Idle,
            has_pending_permission: false,
            has_pending_plan: false,
            archived: false,
            message_count: 0,
            updated_at_secs: 0,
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
        approval_mode,
        switch: None,
        usage: UsageSnapshot::default(),
        usage_limits: Vec::new(),
    }
}

fn request(option_id: &str, value: &str) -> SetConfigOptionRequest {
    SetConfigOptionRequest {
        option_id: option_id.to_owned(),
        value: value.to_owned(),
    }
}

fn denied(bridge: &RemoteBridge, detail: Option<&ChatDetailDto>, id: &str, value: &str) -> bool {
    permission_change_denied(bridge, detail, &request(id, value)).is_some()
}

#[test]
fn claude_mode_is_never_set_directly() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    let claude = chat(ProviderId::Claude, Some(ApprovalMode::Ask));
    assert!(denied(&bridge, Some(&claude), "mode", "bypassPermissions"));
    assert!(denied(&bridge, Some(&claude), "mode", "default"));
    // Other agents keep their own mode option.
    let cursor = chat(ProviderId::Cursor, None);
    assert!(!denied(&bridge, Some(&cursor), "mode", "agent"));
    Ok(())
}

#[test]
fn raising_permissions_needs_remote_approvals() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    let asking = chat(ProviderId::Claude, Some(ApprovalMode::Ask));
    assert!(denied(&bridge, Some(&asking), "creso_permission", "auto"));
    assert!(denied(
        &bridge,
        Some(&asking),
        "creso_permission",
        "full_auto"
    ));
    assert!(!denied(&bridge, Some(&asking), "creso_permission", "ask"));
    assert!(!denied(&bridge, Some(&asking), "creso_permission", "plan"));
    // Leaving plan for the mode the workspace already has raises nothing.
    let full = chat(ProviderId::Claude, Some(ApprovalMode::AutoApprove));
    assert!(!denied(
        &bridge,
        Some(&full),
        "creso_permission",
        "full_auto"
    ));
    assert!(!denied(&bridge, Some(&full), "creso_permission", "auto"));
    // Without a known chat, anything above Ask counts as raising.
    assert!(denied(&bridge, None, "creso_permission", "auto"));
    assert!(!denied(&bridge, None, "creso_permission", "ask"));

    bridge.set_allow_approvals(true);
    assert!(!denied(
        &bridge,
        Some(&asking),
        "creso_permission",
        "full_auto"
    ));
    Ok(())
}
