use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, SystemTime};

use crate::baseline::tests::git;
use crate::{HistoryLimits, HistoryStore, RevertPlan, TurnRef};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const BASE: &str = "1\n2\n3\n4\n5\n6\n";

/// A project with a turn that goes on while the program that records changes.
struct Scene {
    _folder: tempfile::TempDir,
    root: PathBuf,
    data: PathBuf,
    turn: TurnRef,
    started: SystemTime,
}

impl Scene {
    fn new(with_git: bool) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().canonicalize()?.join("project");
        fs::create_dir(&root)?;
        for file in ["a.txt", "b.txt"] {
            fs::write(root.join(file), BASE)?;
        }
        if with_git {
            git(&root, &["init", "-q"])?;
            git(&root, &["config", "core.autocrlf", "false"])?;
            git(&root, &["add", "."])?;
            git(&root, &["commit", "-q", "-m", "init"])?;
        }
        // Files get their time from a clock that is a little behind.
        thread::sleep(Duration::from_millis(20));
        Ok(Self {
            data: folder.path().join("history"),
            _folder: folder,
            root,
            turn: TurnRef {
                chat_id: "chat".into(),
                prompt_id: 1,
            },
            started: SystemTime::now(),
        })
    }

    /// Another program that records from now on.
    fn recorder(&self) -> TestResult<HistoryStore> {
        let store = HistoryStore::new(&self.root, &self.data, HistoryLimits::default());
        store.start_session()?;
        Ok(store)
    }

    fn claim(&self, store: &HistoryStore, file: &str) -> TestResult {
        let paths = [self.root.join(file)];
        store.record_claim(&self.turn, "Agent", self.started, SystemTime::now(), &paths)?;
        Ok(())
    }

    fn write(&self, file: &str, text: &str) -> TestResult {
        thread::sleep(Duration::from_millis(20));
        fs::write(self.root.join(file), text)?;
        thread::sleep(Duration::from_millis(20));
        Ok(())
    }

    fn seen(&self, store: &HistoryStore, file: &str) -> TestResult {
        store.record_changes(&[(self.root.join(file), SystemTime::now())])?;
        Ok(())
    }

    fn undo(&self, store: &HistoryStore) -> TestResult<RevertPlan> {
        let plan = store.plan_turn_revert(&self.turn, &BTreeSet::new())?;
        store.apply_revert(plan.clone(), &BTreeSet::new());
        Ok(plan)
    }

    fn read(&self, file: &str) -> TestResult<String> {
        Ok(fs::read_to_string(self.root.join(file))?)
    }
}

#[test]
fn a_turn_is_undone_that_two_programs_recorded() -> TestResult {
    for with_git in [false, true] {
        let scene = Scene::new(with_git)?;
        let editor = scene.recorder()?;
        scene.claim(&editor, "a.txt")?;
        scene.write("a.txt", "1\nA\n3\n4\n5\n6\n")?;
        scene.seen(&editor, "a.txt")?;
        editor.release();

        // Nobody records while it is written.
        scene.write("a.txt", "1\nA\n3\nB\n5\n6\n")?;
        let manager = scene.recorder()?;
        scene.claim(&manager, "a.txt")?;
        scene.write("a.txt", "1\nA\n3\nB\n5\nC\n")?;
        scene.seen(&manager, "a.txt")?;
        scene.claim(&manager, "a.txt")?;
        manager.record_turn_end(&scene.turn, SystemTime::now())?;
        manager.release();

        let editor = scene.recorder()?;
        let plan = scene.undo(&editor)?;
        assert_eq!(plan.conflicts(), [], "with Git: {with_git}");
        assert_eq!(scene.read("a.txt")?, BASE, "with Git: {with_git}");
    }
    Ok(())
}

#[test]
fn a_change_nobody_recorded_is_named_and_not_half_undone() -> TestResult {
    for with_git in [false, true] {
        let scene = Scene::new(with_git)?;
        let editor = scene.recorder()?;
        editor.release();
        scene.write("a.txt", "1\nA\n3\n4\n5\n6\n")?;
        let manager = scene.recorder()?;
        scene.claim(&manager, "a.txt")?;
        scene.claim(&manager, "b.txt")?;
        for file in ["a.txt", "b.txt"] {
            scene.write(file, "1\nA\n3\n4\n5\nC\n")?;
            scene.seen(&manager, file)?;
        }
        manager.release();

        let editor = scene.recorder()?;
        let plan = scene.undo(&editor)?;
        let conflicts: Vec<_> = plan.conflicts().iter().map(|file| &file.path).collect();
        assert_eq!(conflicts, [&PathBuf::from("a.txt")], "with Git: {with_git}");
        assert_eq!(scene.read("a.txt")?, "1\nA\n3\n4\n5\nC\n");
        assert_eq!(scene.read("b.txt")?, BASE);
    }
    Ok(())
}

#[test]
fn a_claim_from_before_the_files_are_known_is_checked() -> TestResult {
    let scene = Scene::new(false)?;
    scene.write("a.txt", "1\nA\n3\n4\n5\n6\n")?;
    let store = HistoryStore::new(&scene.root, &scene.data, HistoryLimits::default());
    scene.claim(&store, "a.txt")?;
    assert_eq!(scene.undo(&store)?.conflicts().len(), 0);
    store.start_session()?;
    assert_eq!(scene.undo(&store)?.conflicts().len(), 1);
    Ok(())
}

#[test]
fn a_change_from_before_the_turn_is_not_missed() -> TestResult {
    let mut scene = Scene::new(true)?;
    scene.write("a.txt", "1\nUSER\n3\n4\n5\n6\n")?;
    scene.started = SystemTime::now();
    let store = scene.recorder()?;
    scene.claim(&store, "a.txt")?;
    scene.write("a.txt", "1\nUSER\n3\n4\n5\nA\n")?;
    scene.seen(&store, "a.txt")?;
    let plan = scene.undo(&store)?;
    assert_eq!(plan.conflicts(), []);
    assert_eq!(scene.read("a.txt")?, "1\nUSER\n3\n4\n5\n6\n");
    Ok(())
}

#[test]
fn a_change_of_two_agents_in_between_is_not_given_to_one() -> TestResult {
    let scene = Scene::new(false)?;
    let other = TurnRef {
        chat_id: "other".into(),
        prompt_id: 1,
    };
    let editor = scene.recorder()?;
    scene.claim(&editor, "a.txt")?;
    scene.write("a.txt", "1\nA\n3\n4\n5\n6\n")?;
    scene.seen(&editor, "a.txt")?;
    editor.release();
    scene.write("a.txt", "1\nA\n3\nB\n5\n6\n")?;

    let manager = scene.recorder()?;
    let paths = [scene.root.join("a.txt")];
    manager.record_claim(&other, "Other", scene.started, SystemTime::now(), &paths)?;
    scene.claim(&manager, "a.txt")?;
    let plan = scene.undo(&manager)?;
    assert_eq!(plan.conflicts().len(), 1);
    assert_eq!(scene.read("a.txt")?, "1\nA\n3\nB\n5\n6\n");
    Ok(())
}
