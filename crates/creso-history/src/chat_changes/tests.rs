use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::blobs::BlobStore;
use crate::{ChatFileChange, HistoryError, HistoryLimits, HistoryStore, TurnRef};

type TestResult = Result<(), Box<dyn Error>>;

fn ms(value: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000) + Duration::from_millis(value)
}

fn turn(chat: &str, prompt_id: u64) -> TurnRef {
    TurnRef {
        chat_id: chat.into(),
        prompt_id,
    }
}

struct Project {
    _root_dir: tempfile::TempDir,
    data_dir: tempfile::TempDir,
    root: PathBuf,
    store: HistoryStore,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Result<Self, Box<dyn Error>> {
        let root_dir = tempfile::tempdir()?;
        let data_dir = tempfile::tempdir()?;
        let root = root_dir.path().canonicalize()?;
        for (key, text) in files {
            fs::write(root.join(key), text)?;
        }
        let store = HistoryStore::new(&root, data_dir.path(), HistoryLimits::default());
        store.start_session()?;
        Ok(Self {
            _root_dir: root_dir,
            data_dir,
            root,
            store,
        })
    }

    fn write(&self, key: &str, text: &str, at: u64) -> TestResult {
        let path = self.root.join(key);
        fs::write(&path, text)?;
        self.store.record_changes(&[(path, ms(at))])?;
        Ok(())
    }

    /// One agent turn that claims `key`, writes it at `start + 100`, and ends at `start + 200`.
    fn agent_edit(&self, turn: &TurnRef, key: &str, text: &str, start: u64) -> TestResult {
        let path = vec![self.root.join(key)];
        let label = turn.chat_id.as_str();
        self.store
            .record_claim(turn, label, ms(start), ms(start), &path)?;
        self.write(key, text, start + 100)?;
        self.store
            .record_claim(turn, label, ms(start), ms(start + 120), &path)?;
        self.store.record_turn_end(turn, ms(start + 200))?;
        Ok(())
    }

    /// The stored object holding `text`.
    fn object(&self, text: &str) -> Result<PathBuf, Box<dyn Error>> {
        let id = BlobStore::id_for(text);
        for entry in fs::read_dir(self.data_dir.path())? {
            let path = BlobStore::new(&entry?.path()).path_for(&id)?;
            if path.is_file() {
                return Ok(path);
            }
        }
        Err(format!("no stored object for {text:?}").into())
    }
}

#[test]
fn lists_the_files_of_one_chat_with_line_counts_and_turns() -> TestResult {
    let p = Project::new(&[("x.txt", "1\n2\n3\n"), ("y.txt", "a\n"), ("z.txt", "z\n")])?;
    p.agent_edit(&turn("a", 1), "x.txt", "1\nTWO\n3\n", 10_000)?;
    p.agent_edit(&turn("b", 1), "z.txt", "zz\n", 20_000)?;
    p.agent_edit(&turn("a", 2), "y.txt", "a\nb\nc\n", 30_000)?;
    p.agent_edit(&turn("a", 3), "x.txt", "1\nTWO\n3\n4\n", 40_000)?;

    let changes = p.store.chat_changes("a")?;
    assert_eq!(
        changes,
        vec![
            ChatFileChange {
                path: "x.txt".into(),
                lines_added: 2,
                lines_removed: 1,
                lines_incomplete: false,
                turns: vec![turn("a", 1), turn("a", 3)],
                unknown_source: false,
            },
            ChatFileChange {
                path: "y.txt".into(),
                lines_added: 2,
                lines_removed: 0,
                lines_incomplete: false,
                turns: vec![turn("a", 2)],
                unknown_source: false,
            },
        ]
    );
    assert_eq!(p.store.chat_changes("nobody")?, Vec::new());
    Ok(())
}

#[test]
fn keeps_unclaimed_changes_during_the_chat_as_unknown_source() -> TestResult {
    let p = Project::new(&[("x.txt", "1\n")])?;
    let first = turn("a", 1);
    p.store
        .record_claim(&first, "a", ms(1_000), ms(1_000), &[p.root.join("x.txt")])?;
    p.write("x.txt", "1\n2\n", 1_100)?;
    // A shell command of the same turn creates a file nobody claims.
    p.write("generated.txt", "g1\ng2\ng3\n", 5_000)?;
    p.store.record_turn_end(&first, ms(6_000))?;
    // Long after the turn ended: the user's own edit is not part of the chat.
    p.write("later.txt", "user\n", 60_000)?;

    let changes = p.store.chat_changes("a")?;
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["generated.txt", "x.txt"]);
    let generated = changes.first().ok_or("missing generated.txt")?;
    assert!(generated.unknown_source);
    assert_eq!(generated.turns, Vec::new());
    assert_eq!((generated.lines_added, generated.lines_removed), (3, 0));
    Ok(())
}

#[test]
fn lists_a_shared_file_once_with_every_contributing_turn() -> TestResult {
    let p = Project::new(&[("x.txt", "1\n")])?;
    let (a, b) = (turn("a", 1), turn("b", 7));
    let path = vec![p.root.join("x.txt")];
    p.store.record_claim(&a, "a", ms(1_000), ms(1_000), &path)?;
    p.store.record_claim(&b, "b", ms(1_000), ms(1_000), &path)?;
    p.write("x.txt", "1\n2\n", 1_050)?;
    p.store.record_claim(&a, "a", ms(1_000), ms(1_100), &path)?;
    p.store.record_claim(&b, "b", ms(1_000), ms(1_100), &path)?;

    let changes = p.store.chat_changes("a")?;
    assert_eq!(changes.len(), 1);
    let shared = changes.first().ok_or("missing x.txt")?;
    assert_eq!(shared.turns, vec![a, b]);
    assert!(!shared.unknown_source);
    Ok(())
}

#[test]
fn counts_what_is_left_after_an_undo_and_drops_fully_undone_files() -> TestResult {
    let p = Project::new(&[("x.txt", "1\n")])?;
    p.agent_edit(&turn("a", 1), "x.txt", "1\n2\n", 10_000)?;
    p.agent_edit(&turn("a", 2), "x.txt", "1\n2\n3\n4\n", 20_000)?;
    let path = p.root.join("x.txt");
    let ids: Vec<u64> = p
        .store
        .timeline(&path, 10)?
        .iter()
        .map(|e| e.version_id)
        .collect();
    let (after_first, baseline) = match ids.as_slice() {
        [_, after_first, baseline] => (*after_first, *baseline),
        other => return Err(format!("unexpected versions {other:?}").into()),
    };

    p.store
        .restore_version(&path, after_first, &std::collections::BTreeSet::new())?;
    let changes = p.store.chat_changes("a")?;
    let x = changes.first().ok_or("missing x.txt")?;
    assert_eq!((x.lines_added, x.lines_removed), (1, 0));
    assert_eq!(x.turns, vec![turn("a", 1), turn("a", 2)]);

    p.store
        .restore_version(&path, baseline, &std::collections::BTreeSet::new())?;
    assert_eq!(p.store.chat_changes("a")?, Vec::new());
    Ok(())
}

#[test]
fn says_when_a_version_cannot_be_read() -> TestResult {
    let p = Project::new(&[("x.txt", "1\n")])?;
    p.agent_edit(&turn("a", 1), "x.txt", "1\n2\n", 10_000)?;
    p.agent_edit(&turn("a", 2), "x.txt", "1\n2\n3\n", 20_000)?;
    p.agent_edit(&turn("a", 3), "x.txt", "1\n2\n3\n4\n", 30_000)?;
    // The content of the second version is damaged.
    fs::write(p.object("1\n2\n")?, [0xff; 8])?;

    let changes = p.store.chat_changes("a")?;
    let x = changes.first().ok_or("missing x.txt")?;
    assert_eq!((x.lines_added, x.lines_removed), (1, 0));
    assert!(x.lines_incomplete);

    let path = p.root.join("x.txt");
    let timeline = p.store.timeline(&path, 10)?;
    let unreadable: Vec<bool> = timeline.iter().map(|entry| entry.unreadable).collect();
    assert_eq!(unreadable, [false, true, true, false]);
    let damaged = timeline.get(2).ok_or("missing second version")?.version_id;
    assert!(matches!(
        p.store.version_text(&path, damaged),
        Err(HistoryError::Io(_))
    ));

    // Undoing names the cause instead of claiming the version is gone.
    let plan = p
        .store
        .plan_turn_revert(&turn("a", 2), &std::collections::BTreeSet::new())?;
    let reason = &plan.conflicts().first().ok_or("no conflict")?.reason;
    assert!(reason.contains("Local history I/O"), "{reason}");

    fs::remove_file(p.object("1\n2\n")?)?;
    assert!(matches!(
        p.store.version_text(&path, damaged),
        Err(HistoryError::MissingVersion)
    ));
    Ok(())
}

#[test]
fn says_when_the_content_before_a_change_is_unknown() -> TestResult {
    let p = Project::new(&[("x.txt", "1\n")])?;
    p.agent_edit(&turn("a", 1), "x.txt", "1\n2\n", 10_000)?;

    // After a restart the file may have changed in between, so the next write has no known
    // content before it.
    p.store.release();
    let store = HistoryStore::new(&p.root, p.data_dir.path(), HistoryLimits::default());
    let path = p.root.join("x.txt");
    fs::write(&path, "1\n2\n3\n4\n")?;
    store.record_changes(&[(path.clone(), ms(20_100))])?;
    let paths = [path.clone()];
    store.record_claim(&turn("a", 2), "a", ms(20_000), ms(20_120), &paths)?;

    let changes = store.chat_changes("a")?;
    let x = changes.first().ok_or("missing x.txt")?;
    assert_eq!((x.lines_added, x.lines_removed), (1, 0));
    assert!(x.lines_incomplete);

    // The version itself can be read, so the timeline does not call it unreadable.
    let timeline = store.timeline(&path, 1)?;
    let entry = timeline.first().ok_or("missing entry")?;
    assert_eq!((entry.lines_added, entry.lines_removed), (0, 0));
    assert!(!entry.unreadable);
    Ok(())
}
