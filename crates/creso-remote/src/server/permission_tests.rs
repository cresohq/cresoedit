//! A paired phone changes a Claude chat's permissions only through its permission control, and
//! raising them above the workspace's approval mode needs "Allow remote approvals".

use creso_agents::{ApprovalMode, ProviderId};

use super::permission_change_denied;
use crate::test_support::empty_chat;
use crate::{ChatDetailDto, RemoteBridge, SetConfigOptionRequest};

fn chat(provider: ProviderId, approval_mode: Option<ApprovalMode>) -> ChatDetailDto {
    let mut chat = empty_chat();
    chat.summary.provider = provider;
    chat.approval_mode = approval_mode;
    chat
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
