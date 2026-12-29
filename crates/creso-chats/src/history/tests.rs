use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, SystemTime};

use creso_chats_client::protocol::{ChatSettings, Command, EditorChange, ForEditor, ToLogic};
use creso_chats_client::turns::TurnActivity;
use creso_core::LocalHistorySettings;
use creso_history::{HistoryLimits, HistoryStore, TurnRef};

use super::{History, finish};
use crate::clients;
use crate::context::Holds;
use crate::testing::TestHost;

type TestResult = Result<(), Box<dyn Error>>;

/// A program that records into a folder of its own.
struct Stage {
    host: TestHost,
    folder: tempfile::TempDir,
    project: PathBuf,
}

impl Stage {
    fn new(history: bool) -> Result<Self, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let project = folder.path().canonicalize()?.join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("a.txt"), "before\n")?;
        let host = TestHost::new();
        host.update(|cx| {
            let own = History::in_folder(folder.path().join("history"));
            Holds::<History>::put_state(cx, own);
            // It goes on with what an editor told that left.
            let id = clients::connect(cx);
            let settings = ChatSettings {
                history: LocalHistorySettings {
                    enabled: history,
                    ..LocalHistorySettings::default()
                },
                ..ChatSettings::default()
            };
            cx.editor_changed(id, vec![EditorChange::Settings(settings)]);
            clients::disconnect(id, cx);
        });
        Ok(Self {
            host,
            folder,
            project,
        })
    }

    fn activity(&self, ended: bool) -> TurnActivity {
        let now = SystemTime::now();
        TurnActivity {
            turn: TurnRef {
                chat_id: "chat".into(),
                prompt_id: 1,
            },
            label: "Agent".into(),
            started: now.checked_sub(Duration::from_millis(500)).unwrap_or(now),
            at: now,
            claim: (!ended).then(|| vec![self.project.join("a.txt")]),
            ended,
        }
    }
}

#[test]
fn an_editor_that_opens_the_project_records_from_then_on() -> TestResult {
    let stage = Stage::new(true)?;
    let (host, project) = (&stage.host, &stage.project);
    let activity = stage.activity(false);
    host.update(|cx| cx.record_turn_activity(activity.clone(), project));
    assert!(host.take_for_editors().is_empty(), "it records by itself");

    let folder = stage.folder.path().join("history");
    let recorded = || {
        let projects = fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut logs = projects.map(|project| project.path().join("log.jsonl"));
        logs.any(|log| fs::read(log).is_ok_and(|log| !log.is_empty()))
    };
    while !recorded() {
        thread::sleep(Duration::from_millis(5));
    }

    let open = |viewer| ToLogic::Request {
        number: viewer,
        command: Command::OpenProject {
            project: project.clone(),
            viewer,
        },
    };
    let id = host.update(|cx| {
        let id = clients::connect(cx);
        clients::receive(id, open(1), cx);
        id
    });
    let told = |host: &TestHost| -> Vec<TurnActivity> {
        let told = host.take_for_editors().into_iter();
        let told = told.filter(|(to, _)| *to == id);
        told.filter_map(|(_, message)| match message {
            ForEditor::TurnActivity { activity, .. } => Some(activity),
            _ => None,
        })
        .collect()
    };
    let again = told(host);
    assert_eq!(again.len(), 2, "first and last");
    assert!(again.iter().all(|again| *again == activity));
    // Its history is free for the editor.
    let store = HistoryStore::new(project, &folder, HistoryLimits::default());
    store.start_session()?;

    let ended = stage.activity(true);
    host.update(|cx| cx.record_turn_activity(ended.clone(), project));
    assert_eq!(told(host), [ended]);
    // A second window, once nothing works.
    host.update(|cx| clients::receive(id, open(2), cx));
    assert_eq!(told(host), []);
    host.update(finish);
    Ok(())
}

#[test]
fn nothing_is_recorded_when_that_is_off() -> TestResult {
    let stage = Stage::new(false)?;
    let activity = stage.activity(false);
    stage
        .host
        .update(|cx| cx.record_turn_activity(activity, &stage.project));
    stage.host.update(finish);
    assert!(!stage.folder.path().join("history").exists());
    Ok(())
}

/// The files of a chat are listed with the limits of the user, or the rest would be removed.
#[test]
fn listing_the_files_of_a_chat_keeps_what_the_user_wants_to_keep() -> TestResult {
    let stage = Stage::new(true)?;
    let (host, project) = (&stage.host, &stage.project);
    let kept = host.update(|cx| {
        let id = clients::connect(cx);
        let settings = ChatSettings {
            history: LocalHistorySettings {
                keep_days: 3650,
                ..LocalHistorySettings::default()
            },
            ..ChatSettings::default()
        };
        cx.editor_changed(id, vec![EditorChange::Settings(settings.clone())]);
        settings.history
    });
    let folder = stage.folder.path().join("history");
    let store = || HistoryStore::new(project, &folder, HistoryLimits::from(&kept));
    let file = project.join("a.txt");
    let years_ago = SystemTime::now()
        .checked_sub(Duration::from_hours(24 * 1000))
        .ok_or("no time")?;
    store().record_changes(&[(file.clone(), years_ago)])?;
    assert_eq!(store().timeline(&file, 10)?.len(), 1);

    let listed = host.update(|cx| cx.chat_file_changes(project, "chat"));
    host.run_until_parked();
    drop(listed);
    assert_eq!(store().timeline(&file, 10)?.len(), 1);
    Ok(())
}
