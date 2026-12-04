
use std::path::{Path, PathBuf};

use notify::event::{CreateKind, DataChange, EventAttributes, Flag, ModifyKind, RenameMode};
use notify::{Event, EventKind};

use super::{ExplorerChanges, is_ignored_watch_path, is_relevant_tree_event};

#[test]
fn filters_noisy_build_and_git_paths() {
    assert!(is_ignored_watch_path(Path::new("/repo/.git/index.lock")));
    assert!(is_ignored_watch_path(Path::new("/repo/target/debug/app")));
    assert!(is_ignored_watch_path(Path::new(
        "/repo/node_modules/pkg/a.js"
    )));
    assert!(is_ignored_watch_path(Path::new(
        "/repo/src/.main.rs.creso-tmp-1234-999"
    )));
    assert!(!is_ignored_watch_path(Path::new("/repo/src/main.rs")));
}

#[test]
fn atomic_save_temps_do_not_dirty_explorer_listings() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/src/.main.rs.creso-tmp-1234-999")),
    );
    assert!(changes.is_empty());
    assert!(!changes.affects_directory(Path::new("/repo/src"), false));
}

#[test]
fn marks_regular_file_modifications_as_relevant() {
    let event = Event {
        kind: EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
        paths: vec![PathBuf::from("/repo/src/main.rs")],
        attrs: EventAttributes::default(),
    };
    assert!(is_relevant_tree_event(&event));
}

#[test]
fn ignores_only_noop_or_ignored_path_events() {
    let event = Event {
        kind: EventKind::Create(CreateKind::File),
        paths: vec![PathBuf::from("/repo/target/debug/app")],
        attrs: EventAttributes::default(),
    };
    assert!(!is_relevant_tree_event(&event));
}

#[test]
fn invalidates_both_rename_parents_and_any_cached_descendants() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path(PathBuf::from("/repo/old/folder"))
            .add_path(PathBuf::from("/repo/new/folder")),
    );
    assert!(changes.affects_directory(Path::new("/repo/old"), true));
    assert!(changes.affects_directory(Path::new("/repo/new"), true));
    assert!(changes.affects_directory(Path::new("/repo/old/folder/sub"), true));
    assert!(!changes.affects_directory(Path::new("/repo"), true));
    assert!(!changes.affects_directory(Path::new("/repo/other"), true));
    assert!(changes.affects_quick_open());
}

#[test]
fn tracks_build_root_changes_for_the_explorer() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/target/debug/new")),
    );
    assert!(changes.affects_directory(Path::new("/repo/target/debug"), false));
    assert!(!changes.affects_directory(Path::new("/repo/target"), false));
    assert!(!changes.affects_quick_open());
}

#[test]
fn regular_writes_keep_listings_but_ignore_rule_writes_invalidate_descendants() {
    let mut changes = ExplorerChanges::default();
    let write = EventKind::Modify(ModifyKind::Data(DataChange::Content));
    changes.record(&Event::new(write).add_path(PathBuf::from("/repo/src/main.rs")));
    assert!(changes.is_empty());

    changes.record(&Event::new(write).add_path(PathBuf::from("/repo/src/.gitignore")));
    assert!(changes.affects_directory(Path::new("/repo/src/nested"), true));
    assert!(!changes.affects_directory(Path::new("/repo/src/nested"), false));
    assert!(!changes.affects_directory(Path::new("/repo/lib"), true));
    assert!(changes.affects_quick_open());
}

#[test]
fn dropped_events_request_a_full_refresh() {
    let mut changes = ExplorerChanges::default();
    changes.record(&Event::new(EventKind::Other).set_flag(Flag::Rescan));
    assert!(changes.affects_directory(Path::new("/repo/any"), true));
    assert!(changes.affects_quick_open());
}

#[test]
fn git_directory_create_requests_rediscovery_only_without_repo() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &Event::new(EventKind::Create(CreateKind::Folder)).add_path(PathBuf::from("/repo/.git")),
    );
    assert!(changes.needs_git_rediscovery(false));
    // Existing repos must not rediscover — Git writes under `.git` continuously.
    assert!(!changes.needs_git_rediscovery(true));
}

#[test]
fn nested_git_path_requests_rediscovery_only_without_repo() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &Event::new(EventKind::Create(CreateKind::File)).add_path(PathBuf::from("/repo/.git/HEAD")),
    );
    assert!(changes.needs_git_rediscovery(false));
    assert!(!changes.needs_git_rediscovery(true));
}

#[test]
fn ordinary_file_changes_do_not_request_rediscovery() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/src/main.rs")),
    );
    assert!(!changes.needs_git_rediscovery(true));
    assert!(!changes.needs_git_rediscovery(false));
}

#[test]
fn rescan_without_repo_requests_rediscovery() {
    let mut changes = ExplorerChanges::default();
    changes.record(&Event::new(EventKind::Other).set_flag(Flag::Rescan));
    assert!(changes.needs_git_rediscovery(false));
    assert!(!changes.needs_git_rediscovery(true));
}

#[test]
fn changed_paths_tracks_concrete_files_and_filters_ignored_paths() {
    let mut changes = super::ChangedPaths::default();
    changes.record(
        &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/repo/src/main.rs")),
    );
    changes.record(
        &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/repo/target/debug/cresoedit")),
    );
    changes.record(
        &Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/src/.main.rs.creso-tmp-1-2")),
    );
    assert!(!changes.is_empty());
    assert!(!changes.needs_rescan());
    assert!(changes.affects_path(Path::new("/repo/src/main.rs")));
    assert!(!changes.affects_path(Path::new("/repo/src/other.rs")));
    assert_eq!(changes.paths().len(), 1);
}

#[test]
fn changed_paths_escalates_to_rescan_on_gitignore_or_rescan_flag() {
    let mut ignore_change = super::ChangedPaths::default();
    ignore_change.record(
        &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/repo/.gitignore")),
    );
    assert!(ignore_change.needs_rescan());
    assert!(ignore_change.affects_path(Path::new("/repo/any/file.rs")));
    assert!(ignore_change.into_paths().is_none());

    let mut rescan_flag = super::ChangedPaths::default();
    rescan_flag.record(&Event::new(EventKind::Other).set_flag(Flag::Rescan));
    assert!(rescan_flag.needs_rescan());
}
