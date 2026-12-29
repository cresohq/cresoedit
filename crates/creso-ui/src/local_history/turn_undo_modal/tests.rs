use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use creso_chats_client::copy::ChatKey;
use creso_history::{HistoryLimits, HistoryStore, RevertConflict, TurnRef};

use super::state::{TurnUndoState, modal_subtitle, modal_title_for_preview};

#[test]
fn formats_preview_titles_and_subtitles() {
    assert_eq!(
        modal_title_for_preview(0),
        "These changes cannot be undone automatically"
    );
    assert_eq!(
        modal_title_for_preview(1),
        "Undo this message's changes in 1 file?"
    );
    assert_eq!(
        modal_title_for_preview(3),
        "Undo this message's changes in 3 files?"
    );

    assert_eq!(modal_subtitle(0, 1, 0), "1 skipped · Esc");
    assert_eq!(modal_subtitle(2, 3, 0), "2 to restore · 3 skipped · Esc");
    assert_eq!(
        modal_subtitle(2, 3, 1),
        "2 to restore · 3 skipped · 1 restored in history · Esc"
    );
}

#[test]
fn late_conflicts_tracks_restored_files_and_resolves_against_store_root() {
    let root = PathBuf::from("/tmp/creso-worktree-example");
    let store = Arc::new(HistoryStore::new(
        &root,
        Path::new("/tmp/creso-history-data"),
        HistoryLimits::default(),
    ));
    let conflicts = vec![
        RevertConflict {
            path: PathBuf::from("src/a.rs"),
            reason: String::from("File changed after the preview"),
        },
        RevertConflict {
            path: PathBuf::from("src/b.rs"),
            reason: String::from("Someone else changed the same lines afterwards"),
        },
    ];
    let mut state = TurnUndoState::late_conflicts(store, conflicts);
    assert_eq!(state.title(), "Some files changed during the undo");
    assert_eq!(state.subtitle(), "2 skipped · Esc");
    assert!(!state.has_apply_action());
    assert!(!state.is_applying());
    assert!(state.take_apply_payload().is_none());
    assert_eq!(
        state.conflict_abs_path(Path::new("src/a.rs")),
        root.join("src/a.rs")
    );

    state.set_notice(Some(String::from("Temporary notice")));
    let first_req = state.begin_loading_history(PathBuf::from("src/a.rs"));
    assert!(first_req.is_some());
    assert!(state.notice().is_none());
    assert!(state.is_loading_history());
    // Concurrent history load is rejected while one is already in flight.
    assert!(
        state
            .begin_loading_history(PathBuf::from("src/b.rs"))
            .is_none()
    );
    if let Some((modal_id, req_id)) = first_req {
        assert!(state.matches_history_request(modal_id, req_id));
        assert!(!state.matches_history_request(modal_id + 1, req_id));
        assert!(!state.matches_history_request(modal_id, req_id + 1));
    }
    state.clear_loading_history();
    assert!(!state.is_loading_history());

    state.set_notice(Some(String::from("No history")));
    state.mark_restored(PathBuf::from("src/a.rs"));
    assert!(state.is_restored(Path::new("src/a.rs")));
    assert!(!state.is_restored(Path::new("src/b.rs")));
    assert!(state.notice().is_none());
    assert!(!state.is_loading_history());
    assert_eq!(state.subtitle(), "2 skipped · 1 restored in history · Esc");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "unit test sets up a temporary project directory for HistoryStore::plan_turn_revert"
)]
fn preview_state_exposes_clean_and_conflicted_files_and_blocks_double_apply()
-> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let raw_project_root = dir.path().join("project");
    let data_root = dir.path().join("data");
    std::fs::create_dir_all(&raw_project_root)?;
    let project_root = raw_project_root.canonicalize()?;
    let clean_path = project_root.join("clean.txt");
    let conflict_path = project_root.join("conflict.txt");
    std::fs::write(&clean_path, "line1\nline2\n")?;
    std::fs::write(&conflict_path, "a\nb\nc\n")?;

    let store = Arc::new(HistoryStore::new(
        &project_root,
        &data_root,
        HistoryLimits::default(),
    ));
    store.start_session()?;

    let turn = TurnRef {
        chat_id: String::from("chat-1"),
        prompt_id: 7,
    };
    // The clock of the files is a little behind: they are clearly older than the turn.
    let t1 = SystemTime::now() + std::time::Duration::from_secs(1);
    store.record_claim(
        &turn,
        "Claude · Refactor",
        t1,
        t1,
        &[clean_path.clone(), conflict_path.clone()],
    )?;
    std::fs::write(&clean_path, "line1\nchanged by agent\n")?;
    std::fs::write(&conflict_path, "a\nagent line\nc\n")?;
    let t_edit = t1 + std::time::Duration::from_millis(100);
    store.record_changes(&[(clean_path, t_edit), (conflict_path.clone(), t_edit)])?;

    // Later edit on the exact same line creates a conflict in conflict.txt.
    let t2 = t1 + std::time::Duration::from_secs(60);
    std::fs::write(&conflict_path, "a\nuser edit\nc\n")?;
    store.record_changes(&[(conflict_path, t2)])?;

    let plan = store.plan_turn_revert(&turn, &BTreeSet::new())?;
    assert_eq!(plan.file_count(), 1);
    assert_eq!(plan.conflicts().len(), 1);

    let mut state = TurnUndoState::preview(ChatKey::PREVIEW, plan, Arc::clone(&store));
    assert_eq!(state.title(), "Undo this message's changes in 1 file?");
    assert_eq!(state.subtitle(), "1 to restore · 1 skipped · Esc");
    assert_eq!(state.restore_paths(), &[PathBuf::from("clean.txt")]);
    assert_eq!(state.conflicts().len(), 1);
    assert!(state.has_apply_action());
    assert!(!state.is_applying());

    // Apply is blocked while a Local History load is in flight.
    let history_req = state.begin_loading_history(PathBuf::from("conflict.txt"));
    assert!(history_req.is_some());
    assert!(state.take_apply_payload().is_none());
    state.clear_loading_history();

    let taken = state.take_apply_payload();
    assert!(taken.is_some());
    assert!(state.is_applying());
    // Loading history is blocked while apply_revert is in flight.
    assert!(
        state
            .begin_loading_history(PathBuf::from("conflict.txt"))
            .is_none()
    );
    // A second apply click must be ignored while the first revert is in flight.
    assert!(state.take_apply_payload().is_none());
    // File lists remain visible while apply_revert is running.
    assert_eq!(state.restore_paths(), &[PathBuf::from("clean.txt")]);
    assert_eq!(state.conflicts().len(), 1);
    Ok(())
}
