//! Chats follow their renamed project folder.

use creso_core::FolderMove;

use super::*;

#[test]
fn chats_and_archive_follow_the_folder() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let base = dir.path().canonicalize()?;
    let store_dir = base.join("chats");
    let (old, new) = (base.join("old"), base.join("new"));
    let (old_pilot, new_pilot) = (base.join("pilot-old"), base.join("pilot-new"));
    fs::create_dir(&old)?;

    let mut store = WorkspaceChatStore::load_from(&store_dir, &old);
    let mut open = sample_chat("open", "Open", &old_pilot.join("worktrees/issue-1"), false);
    open.target = Some(TargetBinding {
        extension: "test".into(),
        id: "copy".into(),
        name: "Copy".into(),
        location: old.join("copy"),
        base: "abc".into(),
    });
    store.chats.push(open);
    store.archive.push(ArchivedChat::pending(sample_chat(
        "done", "Done", &old, true,
    )));
    store.archive_dirty = true;
    store.take_persist_snapshot().save_to(&store_dir, &old)?;

    fs::rename(&old, &new)?;
    let project = FolderMove::new(&old, &new);
    let folders = [project.clone(), FolderMove::new(&old_pilot, &new_pilot)];
    WorkspaceChatStore::follow_folder_move(&store_dir, &project, &folders)?;

    let moved = WorkspaceChatStore::load_from(&store_dir, &new);
    assert!(moved.load_error().is_none());
    let open = moved.chats.first().ok_or("open chat is missing")?;
    assert_eq!(open.cwd, new_pilot.join("worktrees/issue-1"));
    assert_eq!(open.messages.len(), 1);
    assert_eq!(
        open.target.as_ref().map(|target| target.location.clone()),
        Some(new.join("copy"))
    );
    let archived = moved.archive.first().ok_or("archived chat is missing")?;
    assert_eq!(archived.load_from(&store_dir, &new)?.cwd, new);
    let left = WorkspaceChatStore::load_from(&store_dir, &old);
    assert!(left.chats.is_empty() && left.archive.is_empty());
    Ok(())
}
