use std::path::Path;

use super::{WorkspaceOverviewDto, workspace_id_for_path};

#[test]
fn workspace_id_for_path_is_deterministic_and_distinct() {
    let a1 = workspace_id_for_path(Path::new("/tmp/creso-a"));
    let a2 = workspace_id_for_path(Path::new("/tmp/creso-a"));
    let b = workspace_id_for_path(Path::new("/tmp/creso-b"));

    assert_eq!(a1, a2);
    assert_ne!(a1, b);
    assert!(a1.starts_with("ws-"));
    assert_eq!(a1.len(), 3 + 16);
}

#[test]
fn overview_deserializes_legacy_json_without_window_open_or_pinned()
-> Result<(), Box<dyn std::error::Error>> {
    let raw = r#"{
        "id": "ws-0123456789abcdef",
        "name": "cresoedit",
        "path": "/tmp/cresoedit",
        "active_chat_count": 1,
        "archived_chat_count": 2,
        "working_count": 0,
        "approval_count": 0,
        "error_count": 0,
        "git_branch": "main",
        "git_dirty_count": 0
    }"#;
    let dto: WorkspaceOverviewDto = serde_json::from_str(raw)?;
    assert!(!dto.window_open);
    assert!(!dto.pinned);
    Ok(())
}
