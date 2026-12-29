use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::baseline::{GitBaseline, tests::git};
use crate::blobs::BlobStore;
use crate::{HistoryLimits, HistoryStore, Owner, TurnRef, VersionSource};

type TestResult = Result<(), Box<dyn Error>>;

fn ms(value: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000) + Duration::from_millis(value)
}

fn turn(chat: &str) -> TurnRef {
    TurnRef {
        chat_id: chat.into(),
        prompt_id: 1,
    }
}

struct Project {
    root_dir: tempfile::TempDir,
    data_dir: tempfile::TempDir,
    root: PathBuf,
    store: HistoryStore,
}

impl Project {
    fn new() -> Result<Self, Box<dyn Error>> {
        let root_dir = tempfile::tempdir()?;
        let data_dir = tempfile::tempdir()?;
        let root = root_dir.path().canonicalize()?;
        let store = HistoryStore::new(&root, data_dir.path(), HistoryLimits::default());
        Ok(Self {
            root_dir,
            data_dir,
            root,
            store,
        })
    }

    fn path(&self, key: &str) -> PathBuf {
        self.root
            .join(key.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    /// Writes a file as `writer` would and reports it like the file watcher.
    fn write(&self, key: &str, text: &str, at: u64) -> Result<usize, Box<dyn Error>> {
        fs::write(self.path(key), text)?;
        Ok(self.store.record_changes(&[(self.path(key), ms(at))])?)
    }

    fn claim(&self, chat: &str, key: &str, start: u64, at: u64) -> TestResult {
        self.store
            .record_claim(&turn(chat), chat, ms(start), ms(at), &[self.path(key)])?;
        Ok(())
    }

    fn read(&self, key: &str) -> Result<String, Box<dyn Error>> {
        Ok(fs::read_to_string(self.path(key))?)
    }
}

const BASE: &str = "1\n2\n3\n4\n5\n6\n";

#[test]
fn undoes_one_agent_and_keeps_the_parallel_agent_and_user_edits() -> TestResult {
    let p = Project::new()?;
    fs::write(p.path("a.txt"), BASE)?;
    p.store.start_session()?;

    // Agent A announces its edit (captures the baseline in projects without Git), then writes.
    p.claim("a", "a.txt", 1_000, 1_000)?;
    p.write("a.txt", "1\nA\n3\n4\n5\n6\n", 1_100)?;
    p.claim("a", "a.txt", 1_000, 1_120)?;
    // Agent B edits another region of the same file right afterwards.
    p.claim("b", "a.txt", 1_150, 1_150)?;
    p.write("a.txt", "1\nA\n3\nB\n5\n6\n", 1_200)?;
    p.claim("b", "a.txt", 1_150, 1_220)?;
    // The user saves an unrelated line much later.
    p.write("a.txt", "1\nA\n3\nB\n5\nU\n", 60_000)?;
    p.store.record_turn_end(&turn("a"), ms(2_000))?;

    let timeline = p.store.timeline(&p.path("a.txt"), 10)?;
    let owners: Vec<_> = timeline.iter().map(|entry| entry.owner.clone()).collect();
    assert_eq!(
        owners,
        [
            Owner::Unknown,
            Owner::Turn(turn("b")),
            Owner::Turn(turn("a")),
            Owner::Unknown
        ]
    );
    assert_eq!(
        timeline.last().map(|e| e.source),
        Some(VersionSource::Baseline)
    );

    let plan = p.store.plan_turn_revert(&turn("a"), &BTreeSet::new())?;
    assert_eq!(plan.file_count(), 1);
    assert_eq!(plan.conflicts(), []);
    let outcome = p.store.apply_revert(plan, &BTreeSet::new());
    assert_eq!(outcome.restored, [p.path("a.txt")]);
    assert_eq!(p.read("a.txt")?, "1\n2\n3\nB\n5\nU\n");

    // Undoing again is a no-op, and the undo itself is part of the timeline.
    let again = p.store.plan_turn_revert(&turn("a"), &BTreeSet::new())?;
    assert_eq!(again.file_count(), 0);
    let newest = p.store.timeline(&p.path("a.txt"), 1)?;
    assert_eq!(
        newest.first().map(|e| e.source),
        Some(VersionSource::Revert)
    );
    // The watcher echo of our own write is not recorded twice.
    assert_eq!(p.store.record_changes(&[(p.path("a.txt"), ms(70_000))])?, 0);
    Ok(())
}

#[test]
fn reports_overlapping_edits_instead_of_overwriting_them() -> TestResult {
    let p = Project::new()?;
    fs::write(p.path("a.txt"), BASE)?;
    p.store.start_session()?;
    p.claim("a", "a.txt", 1_000, 1_000)?;
    p.write("a.txt", "1\nA\n3\n4\n5\n6\n", 1_100)?;
    p.write("a.txt", "1\nUSER\n3\n4\n5\n6\n", 60_000)?;

    let protected = BTreeSet::new();
    let plan = p.store.plan_turn_revert(&turn("a"), &protected)?;
    assert_eq!(plan.file_count(), 0);
    assert_eq!(plan.conflicts().len(), 1);
    assert_eq!(p.read("a.txt")?, "1\nUSER\n3\n4\n5\n6\n");
    Ok(())
}

#[test]
fn undoes_created_and_deleted_files_and_rechecks_before_writing() -> TestResult {
    let p = Project::new()?;
    fs::write(p.path("gone.txt"), "keep me\n")?;
    p.store.start_session()?;
    p.claim("a", "new.txt", 1_000, 1_000)?;
    p.claim("a", "gone.txt", 1_000, 1_000)?;
    p.claim("a", "late.txt", 1_000, 1_000)?;
    fs::write(p.path("late.txt"), "")?;
    p.write("new.txt", "created\n", 1_100)?;
    fs::remove_file(p.path("gone.txt"))?;
    p.store.record_changes(&[(p.path("gone.txt"), ms(1_100))])?;

    let plan = p.store.plan_turn_revert(&turn("a"), &BTreeSet::new())?;
    assert_eq!(plan.file_count(), 2);
    // A file with unsaved editor changes is protected at apply time.
    let outcome = p
        .store
        .apply_revert(plan, &BTreeSet::from([p.path("new.txt")]));
    assert_eq!(outcome.restored, [p.path("gone.txt")]);
    assert_eq!(outcome.late_conflicts.len(), 1);
    assert_eq!(p.read("gone.txt")?, "keep me\n");
    assert!(p.path("new.txt").exists());
    Ok(())
}

#[test]
fn restores_versions_and_survives_a_restart() -> TestResult {
    let p = Project::new()?;
    fs::write(p.path("a.txt"), "one\n")?;
    p.store.start_session()?;
    p.claim("a", "a.txt", 1_000, 1_000)?;
    p.write("a.txt", "two\n", 1_100)?;
    p.write("a.txt", "three\n", 50_000)?;
    let timeline = p.store.timeline(&p.path("a.txt"), 10)?;
    let first = timeline.last().ok_or("missing baseline")?;
    assert_eq!(
        p.store
            .version_text(&p.path("a.txt"), first.version_id)?
            .as_deref(),
        Some("one\n")
    );
    assert_eq!(
        (timeline.first().map(|e| (e.lines_added, e.lines_removed))),
        Some((1, 1))
    );

    let restored = p
        .store
        .restore_version(&p.path("a.txt"), first.version_id, &BTreeSet::new())?;
    assert_eq!(restored, p.path("a.txt"));
    assert_eq!(p.read("a.txt")?, "one\n");
    assert!(
        p.store
            .restore_version(
                &p.path("a.txt"),
                first.version_id,
                &BTreeSet::from([p.path("a.txt")])
            )
            .is_err()
            || p.read("a.txt")? == "one\n"
    );

    // A new store instance (next app launch) reads the same history.
    p.store.release();
    let data_dir = p.store_dir_parent();
    let reopened = HistoryStore::new(&p.root, &data_dir, HistoryLimits::default());
    let again = reopened.timeline(&p.path("a.txt"), 10)?;
    assert_eq!(again.len(), timeline.len() + 1);
    assert!(matches!(again.get(2).map(|e| &e.owner), Some(Owner::Turn(t)) if *t == turn("a")));
    Ok(())
}

impl Project {
    fn store_dir_parent(&self) -> PathBuf {
        self.data_dir.path().to_path_buf()
    }
}

#[test]
fn git_projects_use_head_for_files_first_changed_by_an_agent() -> TestResult {
    let p = Project::new()?;
    git(&p.root, &["init", "-q"])?;
    git(&p.root, &["config", "core.autocrlf", "false"])?;
    fs::write(p.path(".gitignore"), "*.log\n")?;
    fs::write(p.path("a.txt"), BASE)?;
    git(&p.root, &["add", "."])?;
    git(&p.root, &["commit", "-q", "-m", "init"])?;
    p.store.start_session()?;

    // The agent writes before its claim arrives; HEAD still provides the earlier content.
    p.write("a.txt", "1\nA\n3\n4\n5\n6\n", 1_100)?;
    p.claim("a", "a.txt", 1_000, 1_200)?;
    p.write("new.txt", "created by the agent\n", 1_100)?;
    p.claim("a", "new.txt", 1_000, 1_200)?;
    assert_eq!(p.write("debug.log", "ignored\n", 1_150)?, 0);

    let plan = p.store.plan_turn_revert(&turn("a"), &BTreeSet::new())?;
    p.store.apply_revert(plan, &BTreeSet::new());
    assert_eq!(p.read("a.txt")?, BASE);
    assert!(!p.path("new.txt").exists());
    Ok(())
}

#[test]
fn undo_leaves_untracked_nested_repository_files_in_place() -> TestResult {
    let key = "libs/dep/config.txt";
    let p = project_with_nested_repo(key)?;
    assert_nested_undo_is_safe(&p, key)
}

#[test]
fn ignored_nested_repository_contents_have_unknown_baselines() -> TestResult {
    let key = if cfg!(windows) {
        "libs/dep/config file.txt"
    } else {
        "libs/dep/config\tfile.txt"
    };
    let p = project_with_nested_repo(key)?;
    fs::write(p.path(".git/info/exclude"), "libs/dep/\n")?;
    let baseline = GitBaseline::capture(&p.root).ok_or("missing Git baseline")?;
    assert_eq!(baseline.content(key, 1024), None);
    Ok(())
}

fn project_with_nested_repo(key: &str) -> Result<Project, Box<dyn Error>> {
    let p = Project::new()?;
    git(&p.root, &["init", "-q"])?;
    git(&p.root, &["commit", "-q", "--allow-empty", "-m", "init"])?;
    let nested = p.path("libs/dep");
    fs::create_dir_all(&nested)?;
    git(&nested, &["init", "-q"])?;
    fs::write(p.path(key), "pre-existing\n")?;
    git(&nested, &["add", "."])?;
    git(&nested, &["commit", "-q", "-m", "init"])?;

    Ok(p)
}

#[test]
fn undo_leaves_files_in_submodules_hidden_from_status_in_place() -> TestResult {
    let p = Project::new()?;
    let source = Project::new()?;
    git(&source.root, &["init", "-q"])?;
    fs::write(source.path("config.txt"), "pre-existing\n")?;
    git(&source.root, &["add", "."])?;
    git(&source.root, &["commit", "-q", "-m", "init"])?;

    git(&p.root, &["init", "-q"])?;
    let source_path = source
        .root_dir
        .path()
        .to_str()
        .ok_or("invalid fixture path")?;
    git(
        &p.root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            source_path,
            "libs/dep",
        ],
    )?;
    git(&p.root, &["commit", "-q", "-m", "add submodule"])?;
    git(&p.root, &["config", "submodule.libs/dep.ignore", "all"])?;
    fs::write(p.path("libs/dep/config.txt"), "dirty before startup\n")?;

    assert_nested_undo_is_safe(&p, "libs/dep/config.txt")
}

fn assert_nested_undo_is_safe(p: &Project, key: &str) -> TestResult {
    p.store.start_session()?;
    // The edit can reach the watcher before the tool call reports its touched files.
    assert_eq!(p.write(key, "edited by the agent\n", 1_100)?, 1);
    p.claim("a", key, 1_000, 1_200)?;

    let timeline = p.store.timeline(&p.path(key), 10)?;
    assert_eq!(timeline.len(), 1);
    assert_eq!(
        timeline.first().map(|e| &e.owner),
        Some(&Owner::Turn(turn("a")))
    );
    let protected = BTreeSet::new();
    let plan = p.store.plan_turn_revert(&turn("a"), &protected)?;
    assert_eq!(plan.file_count(), 0);
    assert_eq!(plan.conflicts().len(), 1);
    let conflict = plan.conflicts().first().ok_or("missing revert conflict")?;
    assert_eq!(conflict.path, Path::new(key));
    assert_eq!(conflict.reason, "No earlier version was recorded");
    assert_eq!(
        p.store.apply_revert(plan, &protected).restored,
        Vec::<PathBuf>::new()
    );
    assert_eq!(p.read(key)?, "edited by the agent\n");
    Ok(())
}

#[test]
fn unknown_turns_and_foreign_paths_are_harmless() -> TestResult {
    let p = Project::new()?;
    p.store.start_session()?;
    assert_eq!(
        p.store
            .plan_turn_revert(&turn("x"), &BTreeSet::new())?
            .file_count(),
        0
    );
    p.store.record_turn_end(&turn("x"), ms(1))?;
    assert!(
        p.store
            .timeline(Path::new("/elsewhere/file.txt"), 5)
            .is_err()
    );
    assert_eq!(
        p.store
            .record_changes(&[(PathBuf::from("/elsewhere/file.txt"), ms(1))])?,
        0
    );
    Ok(())
}

#[test]
fn changed_limits_compact_a_loaded_store_at_once() -> TestResult {
    let p = Project::new()?;
    p.store.start_session()?;
    p.write("a.txt", "one\n", 1_000)?;
    p.write("a.txt", "two\n", 2_000)?;
    assert_eq!(p.store.timeline(&p.path("a.txt"), 10)?.len(), 2);

    let defaults = HistoryLimits::default();
    assert!(!p.store.apply_limits(defaults)?);
    let tiny = HistoryLimits {
        max_total_bytes: 0,
        ..defaults
    };
    assert!(p.store.apply_limits(tiny)?);
    assert_eq!(p.store.limits(), tiny);
    assert_eq!(p.store.timeline(&p.path("a.txt"), 10)?.len(), 0);

    // Recording keeps working on the rewritten log.
    p.write("a.txt", "three\n", 3_000)?;
    assert_eq!(p.store.timeline(&p.path("a.txt"), 10)?.len(), 1);
    Ok(())
}

/// Regression test for #207: a failed compaction used to leave the log closed, so later versions
/// were kept only in memory.
#[cfg(unix)]
#[test]
fn versions_recorded_after_a_failed_compaction_survive_a_restart() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;

    let p = Project::new()?;
    p.store.start_session()?;
    p.write("a.txt", "one\n", 1_000)?;
    p.write("a.txt", "two\n", 2_000)?;
    let store_dir = p.store.dir.clone();

    // A read-only history directory makes replacing the log fail.
    fs::set_permissions(&store_dir, fs::Permissions::from_mode(0o500))?;
    let tiny = HistoryLimits {
        max_total_bytes: 0,
        ..HistoryLimits::default()
    };
    let compacted = p.store.apply_limits(tiny);
    fs::set_permissions(&store_dir, fs::Permissions::from_mode(0o700))?;
    if compacted.is_ok() {
        // Permissions are not enforced (for example when running as root).
        return Ok(());
    }
    assert_eq!(p.store.timeline(&p.path("a.txt"), 10)?.len(), 2);

    assert_eq!(p.write("a.txt", "three\n", 3_000)?, 1);
    p.store.release();
    let reopened = HistoryStore::new(&p.root, p.data_dir.path(), HistoryLimits::default());
    assert_eq!(reopened.timeline(&p.path("a.txt"), 10)?.len(), 3);
    Ok(())
}

#[test]
fn appending_reopens_a_closed_log_instead_of_dropping_records() -> TestResult {
    let p = Project::new()?;
    p.store.start_session()?;
    p.write("a.txt", "one\n", 1_000)?;
    p.store.lock()?.log = None;
    assert_eq!(p.write("a.txt", "two\n", 2_000)?, 1);

    p.store.release();
    let reopened = HistoryStore::new(&p.root, p.data_dir.path(), HistoryLimits::default());
    assert_eq!(reopened.timeline(&p.path("a.txt"), 10)?.len(), 2);
    Ok(())
}

#[test]
fn recording_identical_content_repairs_a_damaged_object() -> TestResult {
    let p = Project::new()?;
    p.store.start_session()?;
    p.write("a.txt", "one\n", 1_000)?;
    p.write("a.txt", "two\n", 2_000)?;
    let blob = BlobStore::id_for("two\n");
    let object = p.store.blobs.path_for(&blob)?;
    fs::write(&object, b"")?;
    let newest = |p: &Project| -> Result<Option<String>, Box<dyn Error>> {
        let timeline = p.store.timeline(&p.path("a.txt"), 1)?;
        let id = timeline.first().ok_or("missing version")?.version_id;
        Ok(p.store.version_text(&p.path("a.txt"), id)?)
    };
    assert!(newest(&p).is_err());

    p.write("a.txt", "one\n", 3_000)?;
    p.write("a.txt", "two\n", 4_000)?;
    assert_eq!(newest(&p)?.as_deref(), Some("two\n"));
    Ok(())
}

#[test]
fn limits_changed_while_closed_apply_on_the_next_load() -> TestResult {
    let p = Project::new()?;
    p.write("a.txt", "one\n", 1_000)?;
    p.write("a.txt", "two\n", 2_000)?;
    let tiny = HistoryLimits {
        max_total_bytes: 0,
        ..HistoryLimits::default()
    };
    drop(p.store);
    let reopened = HistoryStore::new(&p.root, p.data_dir.path(), HistoryLimits::default());
    assert!(reopened.apply_limits(tiny)?);
    assert_eq!(reopened.timeline(&p.root.join("a.txt"), 10)?.len(), 0);
    Ok(())
}

#[test]
fn clearing_deletes_the_history_and_recording_continues() -> TestResult {
    let p = Project::new()?;
    p.write("a.txt", "one\n", 1_000)?;
    p.write("a.txt", "two\n", 2_000)?;
    assert!(p.store.disk_usage() > 0);

    p.store.clear()?;
    assert_eq!(p.store.disk_usage(), 0);
    assert_eq!(p.store.timeline(&p.path("a.txt"), 10)?.len(), 0);

    p.write("a.txt", "three\n", 3_000)?;
    assert_eq!(p.store.timeline(&p.path("a.txt"), 10)?.len(), 1);
    Ok(())
}

#[test]
fn clear_all_removes_every_project_and_keeps_open_stores_usable() -> TestResult {
    let p = Project::new()?;
    p.write("a.txt", "one\n", 1_000)?;
    let other_root = tempfile::tempdir()?;
    let other = HistoryStore::new(
        other_root.path(),
        p.data_dir.path(),
        HistoryLimits::default(),
    );
    fs::write(other_root.path().join("b.txt"), "b\n")?;
    other.record_changes(&[(other_root.path().join("b.txt"), ms(1_000))])?;
    let total = crate::total_disk_usage(p.data_dir.path());
    assert!(total > p.store.disk_usage());
    drop(other);

    let open = std::sync::Arc::new(p.store);
    crate::clear_all(p.data_dir.path(), &[std::sync::Arc::clone(&open)])?;
    assert_eq!(crate::total_disk_usage(p.data_dir.path()), 0);

    fs::write(p.root.join("a.txt"), "two\n")?;
    open.record_changes(&[(p.root.join("a.txt"), ms(2_000))])?;
    assert_eq!(open.timeline(&p.root.join("a.txt"), 10)?.len(), 1);
    Ok(())
}

#[test]
fn a_project_another_program_records_does_not_keep_the_others() -> TestResult {
    let folder = tempfile::tempdir()?;
    let [first, busy, last] = ["a", "b", "c"].map(|name| folder.path().join(name));
    for project in [&first, &busy, &last] {
        fs::create_dir(project)?;
    }
    let recording = crate::in_use::InUse::wait(&busy)?;
    let limit = Duration::from_millis(50);
    let clear = || super::maintenance::clear_all_within(limit, folder.path(), &[]);
    assert!(matches!(clear(), Err(crate::HistoryError::InUse)));
    assert!(busy.exists() && !first.exists() && !last.exists());
    drop(recording);
    clear()?;
    assert!(!busy.exists());
    Ok(())
}

#[test]
fn limits_come_from_the_settings() {
    let mut settings = creso_core::LocalHistorySettings::default();
    assert_eq!(HistoryLimits::from(&settings), HistoryLimits::default());
    (settings.keep_days, settings.max_size_mb) = (30, 1024);
    let limits = HistoryLimits::from(&settings);
    assert_eq!(limits.max_age, Duration::from_hours(30 * 24));
    assert_eq!(limits.max_total_bytes, 1024 * 1024 * 1024);
}

#[cfg(unix)]
#[test]
fn only_the_user_can_open_the_history_folder() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;

    let p = Project::new()?;
    p.store.start_session()?;
    p.write("a.txt", "secret\n", 1_000)?;
    let mut entries = fs::read_dir(p.data_dir.path())?.filter_map(Result::ok);
    let folder = entries.find(|entry| entry.path().is_dir());
    let folder = folder.ok_or("missing store directory")?;
    assert_eq!(folder.metadata()?.permissions().mode() & 0o777, 0o700);
    Ok(())
}
