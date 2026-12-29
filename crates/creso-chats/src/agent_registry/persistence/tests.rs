use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use creso_agents::{ChatStorePersistSnapshot, WorkspaceChatStore};

use super::{
    STREAM_PERSIST_MIN_INTERVAL, WorkspaceSaveSlot, enqueue_workspace_save, load_workspace,
    mark_workspace_saved, retain_failed_save, should_schedule_stream_persist,
    take_next_workspace_save,
};

#[test]
fn chats_of_an_ssh_project_load_again() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let cwd = Path::new("ssh://devbox/srv/app");
    let mut saved = WorkspaceChatStore::default();
    let title = saved.next_chat_title();
    saved.save_to(dir.path(), cwd)?;

    let slots = Mutex::new(HashMap::new());
    let (exists, mut loaded) = load_workspace(&slots, dir.path(), cwd);
    assert!(exists);
    assert_eq!(loaded, saved);
    assert_ne!(loaded.next_chat_title(), title);

    let gone = dir.path().join("unplugged project");
    saved.save_to(dir.path(), &gone)?;
    assert_eq!(load_workspace(&slots, dir.path(), &gone), (false, saved));
    Ok(())
}

#[test]
fn stream_checkpoints_wait_for_the_throttle_window() {
    let start = Instant::now();
    assert!(should_schedule_stream_persist(None, start));
    assert!(!should_schedule_stream_persist(Some(&start), start));
    let before_window = (start + STREAM_PERSIST_MIN_INTERVAL)
        .checked_sub(Duration::from_millis(1))
        .unwrap_or(start);
    assert!(!should_schedule_stream_persist(Some(&start), before_window));
    assert!(should_schedule_stream_persist(
        Some(&start),
        start + STREAM_PERSIST_MIN_INTERVAL
    ));
}

#[test]
fn single_flight_queue_coalesces_overlapping_snapshots_and_preserves_archive() {
    let slots: Mutex<HashMap<PathBuf, WorkspaceSaveSlot>> = Mutex::new(HashMap::new());
    let cwd = PathBuf::from("/tmp/creso-coalesce");

    let with_archive = WorkspaceChatStore::default().full_persist_snapshot();
    assert!(with_archive.includes_archive());
    let active_only = ChatStorePersistSnapshot::default();
    assert!(!active_only.includes_archive());

    assert!(enqueue_workspace_save(&slots, &cwd, 1, with_archive));
    // Active-only writes while revision 1 is pending must not drop the unsaved archive write.
    assert!(!enqueue_workspace_save(
        &slots,
        &cwd,
        2,
        active_only.clone()
    ));
    assert!(!enqueue_workspace_save(&slots, &cwd, 3, active_only));

    let taken = take_next_workspace_save(&slots, &cwd);
    assert_eq!(
        taken.map(|(rev, snap)| (rev, snap.includes_archive())),
        Some((3, true))
    );
    mark_workspace_saved(&slots, &cwd, 3);

    // Next take clears `in_flight` so a later save spawns fresh.
    assert!(take_next_workspace_save(&slots, &cwd).is_none());
    assert!(enqueue_workspace_save(
        &slots,
        &cwd,
        4,
        ChatStorePersistSnapshot::default()
    ));
}

#[test]
fn write_failure_preserves_archive_through_the_next_active_checkpoint() -> Result<(), &'static str>
{
    let slots = Mutex::new(HashMap::new());
    let cwd = PathBuf::from("/tmp/creso-retry-archive");
    let archive = WorkspaceChatStore::default().full_persist_snapshot();
    assert!(enqueue_workspace_save(&slots, &cwd, 1, archive));
    let (revision, failed) = take_next_workspace_save(&slots, &cwd).ok_or("nothing to save")?;
    assert!(!retain_failed_save(&slots, &cwd, revision, failed));
    assert!(enqueue_workspace_save(
        &slots,
        &cwd,
        2,
        ChatStorePersistSnapshot::default()
    ));
    assert_eq!(
        take_next_workspace_save(&slots, &cwd).map(|(rev, snap)| (rev, snap.includes_archive())),
        Some((2, true))
    );
    Ok(())
}
