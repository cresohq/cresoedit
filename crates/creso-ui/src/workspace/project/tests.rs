use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    choose_restored_files, existing_file_paths, should_replace_editor_tabs_on_project_open,
    should_reveal_explorer_on_project_open, tabs_for_workspace_switch,
};

#[test]
fn reveal_explorer_when_opening_first_project() {
    assert!(should_reveal_explorer_on_project_open(false));
}

#[test]
fn keep_sidebar_state_when_switching_projects() {
    assert!(!should_reveal_explorer_on_project_open(true));
}

#[test]
fn restore_files_prefer_override_when_present() {
    let entry_files = vec![PathBuf::from("entry-a.rs"), PathBuf::from("entry-b.rs")];
    let override_files = vec![PathBuf::from("override.rs")];
    assert_eq!(
        choose_restored_files(entry_files, override_files.clone()),
        override_files
    );
}

#[test]
fn restore_files_fall_back_to_entry_when_override_empty() {
    let entry_files = vec![PathBuf::from("entry-a.rs"), PathBuf::from("entry-b.rs")];
    assert_eq!(
        choose_restored_files(entry_files.clone(), Vec::new()),
        entry_files
    );
}

#[test]
fn workspace_switch_replaces_tabs_instead_of_merging() {
    let previous = vec![
        PathBuf::from("/proj-a/main.rs"),
        PathBuf::from("/proj-a/lib.rs"),
    ];
    let restored = vec![PathBuf::from("/proj-b/index.ts")];
    assert_eq!(
        tabs_for_workspace_switch(&previous, restored.clone()),
        restored
    );
    assert_eq!(
        tabs_for_workspace_switch(&previous, Vec::new()),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn replace_editor_tabs_only_when_project_root_changes() {
    let root_a = PathBuf::from("/proj-a");
    let root_b = PathBuf::from("/proj-b");
    assert!(should_replace_editor_tabs_on_project_open(None, &root_a));
    assert!(should_replace_editor_tabs_on_project_open(
        Some(root_a.as_path()),
        &root_b
    ));
    assert!(!should_replace_editor_tabs_on_project_open(
        Some(root_a.as_path()),
        &root_a
    ));
}

#[test]
fn existing_file_paths_filters_out_missing_and_directories()
-> Result<(), Box<dyn std::error::Error>> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let base = std::env::temp_dir().join(format!("creso-ui-project-tests-{nonce}"));
    fs::create_dir_all(&base)?;

    let file_path = base.join("open-me.txt");
    fs::write(&file_path, "ok")?;
    let dir_path = base.join("folder");
    fs::create_dir_all(&dir_path)?;
    let missing_path = base.join("missing.txt");

    let all = vec![
        file_path.clone(),
        dir_path,
        missing_path.clone(),
        base.join("also-missing.txt"),
    ];
    let selected = existing_file_paths(all.clone(), &std::collections::HashSet::new());
    assert_eq!(selected, vec![file_path.clone()]);
    // A new file a launch asked for stays, to open as an empty tab.
    let new = std::collections::HashSet::from([missing_path.clone()]);
    assert_eq!(
        existing_file_paths(all, &new),
        vec![file_path, missing_path]
    );

    fs::remove_dir_all(base)?;
    Ok(())
}

#[test]
fn targeted_disk_reload_only_reads_changed_open_documents() {
    use super::filter_open_documents_for_reload;
    use creso_core::DocumentId;
    use creso_projects::ChangedPaths;

    let root = PathBuf::from("/repo");
    let a = (DocumentId::new(1), PathBuf::from("/repo/src/a.rs"));
    let b = (DocumentId::new(2), PathBuf::from("/repo/src/b.rs"));
    let external = (DocumentId::new(3), PathBuf::from("/other/notes.md"));
    let all = vec![a.clone(), b.clone(), external.clone()];

    // When only `/repo/src/a.rs` changed, do not reload `b.rs` or `external`.
    let only_a = ChangedPaths::from_paths([PathBuf::from("/repo/src/a.rs")]);
    assert_eq!(
        filter_open_documents_for_reload(all.clone(), Some(&root), &only_a, true, false),
        vec![a.clone()]
    );

    // When an unrelated project file changed, reload nothing.
    let unrelated = ChangedPaths::from_paths([PathBuf::from("/repo/src/unrelated.rs")]);
    assert_eq!(
        filter_open_documents_for_reload(all.clone(), Some(&root), &unrelated, true, false),
        Vec::new()
    );

    // External dirty reloads only files outside project root.
    let empty = ChangedPaths::default();
    assert_eq!(
        filter_open_documents_for_reload(all.clone(), Some(&root), &empty, false, true),
        vec![external]
    );

    // Project dirty with empty concrete paths (fallback) reloads in-project tabs only.
    assert_eq!(
        filter_open_documents_for_reload(all, Some(&root), &empty, true, false),
        vec![a, b]
    );
}
