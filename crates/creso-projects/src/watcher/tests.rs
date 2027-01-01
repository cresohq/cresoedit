use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use notify::event::{CreateKind, DataChange, EventAttributes, Flag, ModifyKind, RenameMode};
use notify::{Event, EventKind};

use super::{ChangedPaths, ExplorerChanges, ProjectWatcher, WatchRoots, is_relevant_tree_event};

fn roots() -> WatchRoots {
    WatchRoots {
        given: PathBuf::from("/repo"),
        canonical: None,
    }
}

#[test]
fn filters_noisy_build_and_git_paths() {
    let roots = roots();
    assert!(roots.is_ignored(Path::new("/repo/.git/index.lock")));
    assert!(roots.is_ignored(Path::new("/repo/target/debug/app")));
    assert!(roots.is_ignored(Path::new("/repo/node_modules/pkg/a.js")));
    assert!(roots.is_ignored(Path::new("/repo/src/.main.rs.creso-tmp-1234-999")));
    assert!(!roots.is_ignored(Path::new("/repo/src/main.rs")));
}

#[test]
fn skip_rules_are_relative_to_both_spellings_of_the_watched_root() {
    let roots = WatchRoots {
        given: PathBuf::from("/build/link"),
        canonical: Some(PathBuf::from("/dist/project")),
    };
    for base in ["/build/link", "/dist/project"] {
        let root = Path::new(base);
        assert!(!roots.is_ignored(root));
        assert!(roots.is_ignored(&root.join("target/debug/app")));

        let file = root.join("src/main.rs");
        let event = Event::new(EventKind::Create(CreateKind::File)).add_path(file);
        assert!(is_relevant_tree_event(&roots, &event));
        let mut changes = ExplorerChanges::default();
        changes.record(&roots, &event);
        assert!(changes.affects_quick_open());
    }
}

#[test]
fn atomic_save_temps_do_not_dirty_explorer_listings() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &roots(),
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
    assert!(is_relevant_tree_event(&roots(), &event));
}

#[test]
fn ignores_only_noop_or_ignored_path_events() {
    let event = Event {
        kind: EventKind::Create(CreateKind::File),
        paths: vec![PathBuf::from("/repo/target/debug/app")],
        attrs: EventAttributes::default(),
    };
    assert!(!is_relevant_tree_event(&roots(), &event));
}

#[test]
fn invalidates_both_rename_parents_and_any_cached_descendants() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &roots(),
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
        &roots(),
        &Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/target/debug/new")),
    );
    assert!(changes.affects_directory(Path::new("/repo/target/debug"), false));
    assert!(!changes.affects_directory(Path::new("/repo/target"), false));
    assert!(!changes.affects_quick_open());
}

#[cfg(target_os = "linux")]
#[test]
fn changes_inside_a_possible_placeholder_also_refresh_its_parent_listing() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &roots(),
        &Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/tools/.agents/config")),
    );
    assert!(changes.affects_directory(Path::new("/repo/tools/.agents"), false));
    assert!(changes.affects_directory(Path::new("/repo/tools"), false));
    assert!(!changes.affects_directory(Path::new("/repo"), false));
}

#[test]
fn regular_writes_keep_listings_but_ignore_rule_writes_invalidate_descendants() {
    let mut changes = ExplorerChanges::default();
    let write = EventKind::Modify(ModifyKind::Data(DataChange::Content));
    let roots = roots();
    changes.record(
        &roots,
        &Event::new(write).add_path(PathBuf::from("/repo/src/main.rs")),
    );
    assert!(changes.is_empty());

    changes.record(
        &roots,
        &Event::new(write).add_path(PathBuf::from("/repo/src/.gitignore")),
    );
    assert!(changes.affects_directory(Path::new("/repo/src/nested"), true));
    assert!(!changes.affects_directory(Path::new("/repo/src/nested"), false));
    assert!(!changes.affects_directory(Path::new("/repo/lib"), true));
    assert!(changes.affects_quick_open());
}

#[test]
fn dropped_events_request_a_full_refresh() {
    let mut changes = ExplorerChanges::default();
    changes.record(
        &roots(),
        &Event::new(EventKind::Other).set_flag(Flag::Rescan),
    );
    assert!(changes.affects_directory(Path::new("/repo/any"), true));
    assert!(changes.affects_quick_open());
}

#[test]
fn git_rediscovery_is_requested_only_without_a_repository() {
    let created = |kind, path: &str| Event::new(EventKind::Create(kind)).add_path(path.into());
    for (case, event, rediscover) in [
        (
            "git directory create",
            created(CreateKind::Folder, "/repo/.git"),
            true,
        ),
        (
            "nested git path",
            created(CreateKind::File, "/repo/.git/HEAD"),
            true,
        ),
        (
            "rescan",
            Event::new(EventKind::Other).set_flag(Flag::Rescan),
            true,
        ),
        (
            "ordinary file change",
            created(CreateKind::File, "/repo/src/main.rs"),
            false,
        ),
    ] {
        let mut changes = ExplorerChanges::default();
        changes.record(&roots(), &event);
        assert_eq!(changes.needs_git_rediscovery(false), rediscover, "{case}");
        // Existing repos must not rediscover — Git writes under `.git` continuously.
        assert!(!changes.needs_git_rediscovery(true), "{case}");
    }
}

#[test]
fn changed_paths_tracks_concrete_files_and_filters_ignored_paths() {
    let mut changes = super::ChangedPaths::default();
    let roots = roots();
    changes.record(
        &roots,
        &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/repo/src/main.rs")),
    );
    changes.record(
        &roots,
        &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/repo/target/debug/cresoedit")),
    );
    changes.record(
        &roots,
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
fn changed_paths_name_the_outermost_skipped_folder_only() {
    let mut changes = ChangedPaths::default();
    let kind = EventKind::Modify(ModifyKind::Data(DataChange::Any));
    for path in [
        "/repo/web/dist/node_modules/a.js",
        "/repo/web/dist/index.js",
        "/repo/.DS_Store",
        "/repo/target",
        "/repo/.git/index",
        "/repo/.git/build/x",
        "/repo/src/.main.rs.creso-tmp-1234-999",
    ] {
        changes.record(&roots(), &Event::new(kind).add_path(PathBuf::from(path)));
    }
    assert!(changes.is_empty());
    let folders = ["/repo/web/dist", "/repo/.DS_Store", "/repo/target"];
    assert_eq!(
        changes.skipped_folders(),
        &folders.map(PathBuf::from).into()
    );
}

#[test]
fn changed_paths_escalates_to_rescan_on_gitignore_or_rescan_flag() {
    let mut ignore_change = super::ChangedPaths::default();
    let roots = roots();
    ignore_change.record(
        &roots,
        &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
            .add_path(PathBuf::from("/repo/.gitignore")),
    );
    assert!(ignore_change.needs_rescan());
    assert!(ignore_change.affects_path(Path::new("/repo/any/file.rs")));

    let mut rescan_flag = super::ChangedPaths::default();
    rescan_flag.record(&roots, &Event::new(EventKind::Other).set_flag(Flag::Rescan));
    assert!(rescan_flag.needs_rescan());
}

#[test]
fn watcher_detects_edits_below_a_build_directory() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let work = observe_edit(&temp.path().join("work/project"))?;
    let build = observe_edit(&temp.path().join("build/project"))?;
    assert_eq!(build, work);
    Ok(())
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ObservedEdit {
    changed: HashSet<PathBuf>,
    feed: HashSet<PathBuf>,
}

fn observe_edit(root: &Path) -> Result<ObservedEdit, Box<dyn std::error::Error>> {
    let relative_file = Path::new("src/main.rs");
    let file = root.join(relative_file);
    std::fs::create_dir_all(root.join("src"))?;
    std::fs::write(&file, "old")?;
    let canonical = root.canonicalize()?;
    let relative = |path: PathBuf| {
        path.strip_prefix(root)
            .or_else(|_| path.strip_prefix(&canonical))
            .map(Path::to_path_buf)
    };
    // FSEvents may also report the setup's directory creations along with the edit.
    let is_file = |path: &PathBuf| root.join(path).is_file();
    let watcher = ProjectWatcher::start(root)?;
    let feed = watcher.change_feed();
    feed.set_listening(true);
    std::fs::write(file, "updated")?;

    let mut observed = ObservedEdit::default();
    let mut dirty = false;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        dirty |= watcher.take_dirty();
        let changed = watcher.take_changed_paths();
        if changed.needs_rescan() {
            return Err("unexpected watcher rescan".into());
        }
        for path in changed.paths().iter().cloned() {
            let path = relative(path)?;
            if is_file(&path) {
                observed.changed.insert(path);
            }
        }
        if let Some(batch) = feed.take() {
            assert!(!batch.overflowed());
            for (path, _) in batch.into_changes() {
                let path = relative(path)?;
                if is_file(&path) {
                    observed.feed.insert(path);
                }
            }
        }
        if dirty
            && observed.changed.contains(relative_file)
            && observed.feed.contains(relative_file)
        {
            return Ok(observed);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(format!("missing watcher events for {root:?}: dirty={dirty}, {observed:?}").into())
}

#[test]
fn quick_open_gets_few_changed_files_by_name() {
    let roots = WatchRoots {
        given: PathBuf::from("/link"),
        canonical: Some(PathBuf::from("/repo")),
    };
    let renamed = |path: &str| {
        Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Any)))
            .add_path(PathBuf::from(path))
    };
    let mut changes = ExplorerChanges::default();
    changes.record(&roots, &renamed("/repo/target/debug/app"));
    assert!(!changes.affects_quick_open());

    // An atomic save: the temp file, then the saved file.
    changes.record(&roots, &renamed("/repo/src/.main.rs.creso-tmp-1234-999"));
    changes.record(&roots, &renamed("/repo/src/main.rs"));
    changes.record(&roots, &renamed("/link/src/main.rs"));
    let expected = HashSet::from([PathBuf::from("src/main.rs")]);
    assert_eq!(changes.quick_open_files(), Some(&expected));

    changes.record(&roots, &renamed("/repo/.gitignore"));
    assert!(changes.affects_quick_open());
    assert_eq!(changes.quick_open_files(), None);

    let mut many = ExplorerChanges::default();
    for index in 0..=super::MAX_LISTED_CHANGES {
        many.record(&roots, &renamed(&format!("/repo/{index}.rs")));
    }
    assert!(many.affects_quick_open());
    assert_eq!(many.quick_open_files(), None);
}

#[test]
fn a_late_watcher_reports_missed_changes_once() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let watcher = ProjectWatcher::start(temp.path())?;
    watcher.expect_missed_changes();
    assert!(watcher.take_dirty());
    assert!(watcher.take_changed_paths().needs_rescan());
    let changes = watcher.take_explorer_changes();
    assert!(changes.affects_directory(temp.path(), true));
    assert!(changes.affects_quick_open() && changes.quick_open_files().is_none());
    assert!(!watcher.take_changed_paths().needs_rescan());
    Ok(())
}
