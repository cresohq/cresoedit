//! Routines managed from the phone, against a runner with its own store and a fake agent host.

use std::path::Path;

use creso_agents::{AgentProfilesConfig, ProviderId};
use creso_kit::{AppContext as _, Entity, TestAppContext};
use creso_pilot::routine::{Routine, RunRecord, RunResult, settle_interrupted};
use creso_pilot::{PilotSettings, PilotStore};
use creso_remote::{
    CreateRoutineRequest, EditRoutineRequest, RoutineAction, RoutineAnswer, RoutineError,
    RoutineFields, RoutineFormDto, RoutineReply,
};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::coalesced_writer::CoalescedWriter;
use serde_json::json;
use tempfile::TempDir;

use super::handle;
use crate::automation;
use crate::automation::fake::{FakeHost, STILL_WORKS};
use crate::pilot::PilotHub;
use crate::routines::{RoutineProject, RoutinesHub};

const PROJECT: &str = "/tmp/creso-routines-remote-edit-test";

struct Desk {
    runner: Entity<RoutineProject>,
    _dir: TempDir,
}

impl Desk {
    /// Routines on, with an empty loaded project.
    #[expect(clippy::expect_used, reason = "test setup")]
    fn new(cx: &TestAppContext) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = PilotStore::in_base(dir.path(), Path::new(PROJECT));
        let runner = cx.update(|cx| {
            automation::install(&FakeHost, cx);
            let (writer, _) = CoalescedWriter::new(|_| {});
            let profiles = AgentProfilesConfig::default();
            cx.set_global(SharedAgentProfiles::new(profiles, writer));
            let project = creso_core::canonicalize_project_path(Path::new(PROJECT));
            let pilot = PilotHub::project(&project, cx);
            pilot.update(cx, |pilot, _| {
                pilot.store = store.clone();
                pilot.settings = Some(PilotSettings::default());
            });
            let runner = cx.new(|_| {
                let mut runner = RoutineProject::new(project.clone());
                runner.store = store;
                runner.routines = Some(Vec::new());
                runner
            });
            let mut hub = RoutinesHub::default();
            hub.projects.insert(project, runner.clone());
            cx.set_global(hub);
            runner
        });
        Self { runner, _dir: dir }
    }

    fn routines(&self, cx: &TestAppContext) -> Vec<Routine> {
        cx.read(|cx| self.runner.read(cx).routines.clone().unwrap_or_default())
    }

    fn form(cx: &TestAppContext, id: &str) -> Result<RoutineFormDto, RoutineError> {
        let id = id.to_owned();
        match send(cx, RoutineAction::EditForm { id })? {
            RoutineAnswer::Form(form) => Ok(*form),
            other => Err(RoutineError::Invalid(format!("{other:?}"))),
        }
    }
}

fn send(cx: &TestAppContext, action: RoutineAction) -> Result<RoutineAnswer, RoutineError> {
    let (reply, result) = RoutineReply::new();
    cx.update(|cx| handle(Path::new(PROJECT), action, reply, cx));
    cx.run_until_parked();
    result
        .try_recv()
        .map_err(|_| RoutineError::Invalid(String::from("no answer")))?
}

fn fields(name: &str) -> RoutineFields {
    RoutineFields {
        name: name.to_owned(),
        prompt: String::from("Go"),
        schedule: json!({"repeat": "weekdays", "time": "08:00"}),
        provider: ProviderId::Claude,
        profile_id: None,
        model: None,
        thinking: None,
        folder: creso_pilot::routine::RoutineFolder::Project,
        catch_up: true,
    }
}

fn create(name: &str, request_id: &str, confirm_full_auto: bool) -> RoutineAction {
    RoutineAction::Create(Box::new(CreateRoutineRequest {
        request_id: request_id.to_owned(),
        confirm_full_auto,
        fields: fields(name),
    }))
}

fn edit(id: &str, version: &str, name: &str) -> RoutineAction {
    RoutineAction::Edit {
        id: id.to_owned(),
        request: Box::new(EditRoutineRequest {
            version: version.to_owned(),
            fields: fields(name),
        }),
    }
}

fn saved_id(answer: &Result<RoutineAnswer, RoutineError>) -> String {
    match answer {
        Ok(RoutineAnswer::Saved { id }) => id.clone(),
        other => format!("not saved: {other:?}"),
    }
}

#[creso_kit::test]
fn the_first_routine_needs_the_full_auto_confirmation_once(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    assert_eq!(
        send(cx, create("One", "a", false)),
        Err(RoutineError::NeedsConfirmation)
    );
    assert_eq!(desk.routines(cx), Vec::new());
    let id = saved_id(&send(cx, create("One", "a", true)));
    assert_eq!(Desk::form(cx, &id).map(|f| f.full_auto_confirmed), Ok(true));
    // Remembered for the project: the next routine is not asked again.
    assert!(send(cx, create("Two", "b", false)).is_ok());
    assert_eq!(desk.routines(cx).len(), 2);
    // Saved to disk like a routine of the desktop.
    let on_disk = cx.read(|cx| desk.runner.read(cx).store.load_routines().ok());
    assert_eq!(on_disk.map(|r| r.len()), Some(2));
}

#[creso_kit::test]
fn a_repeated_create_makes_one_routine_and_takes_later_typing(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    let id = saved_id(&send(cx, create("One", "a", true)));
    assert_eq!(saved_id(&send(cx, create("One", "a", true))), id);
    // The answer was lost and the user typed on before saving again.
    assert_eq!(saved_id(&send(cx, create("Better name", "a", true))), id);
    let names: Vec<String> = desk.routines(cx).into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["Better name"]);
    // Changed on the desktop since: not overwritten.
    cx.update(|cx| {
        desk.runner.update(cx, |runner, cx| {
            if let Some(mut routine) = runner.routine(&id).cloned() {
                routine.prompt = String::from("From the desktop");
                runner.upsert(routine, cx);
            }
        });
    });
    assert_eq!(
        send(cx, create("Again", "a", true)),
        Err(RoutineError::Changed)
    );
    // Deleted since: not brought back.
    let delete = RoutineAction::Delete { id };
    assert_eq!(send(cx, delete), Ok(RoutineAnswer::Done));
    assert_eq!(
        send(cx, create("Again", "a", true)),
        Err(RoutineError::Gone)
    );
    assert_eq!(desk.routines(cx), Vec::new());
}

#[creso_kit::test]
fn an_edit_keeps_history_and_pause_and_refuses_a_stale_form(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    let id = saved_id(&send(cx, create("One", "a", true)));
    assert!(send(cx, RoutineAction::Pause { id: id.clone() }).is_ok());
    let run = RoutineAction::Run {
        id: id.clone(),
        request_id: String::from("run"),
    };
    assert!(send(cx, run).is_ok());
    let version = Desk::form(cx, &id).ok().and_then(|form| form.version);
    let version = version.unwrap_or_default();
    assert_eq!(saved_id(&send(cx, edit(&id, &version, "New"))), id);
    let after = desk.routines(cx);
    assert!(
        after
            .iter()
            .all(|r| r.name == "New" && r.paused && r.history.len() == 1)
    );
    // The same edit again is done already; another one from the old form is refused.
    assert_eq!(saved_id(&send(cx, edit(&id, &version, "New"))), id);
    assert_eq!(
        send(cx, edit(&id, &version, "Mine")),
        Err(RoutineError::Changed)
    );
    assert_eq!(
        send(cx, edit("gone", &version, "X")),
        Err(RoutineError::Gone)
    );
    assert_eq!(desk.routines(cx), after);
}

#[creso_kit::test]
fn a_run_starts_once_per_press_and_can_be_stopped(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    let id = saved_id(&send(cx, create("One", "a", true)));
    let run = |request_id: &str| RoutineAction::Run {
        id: id.clone(),
        request_id: request_id.to_owned(),
    };
    assert_eq!(send(cx, run("x")), Ok(RoutineAnswer::Done));
    assert_eq!(send(cx, run("x")), Ok(RoutineAnswer::Done));
    assert_eq!(send(cx, run("y")), Err(RoutineError::Running));
    let results = |cx: &TestAppContext| -> Vec<RunResult> {
        desk.routines(cx)
            .iter()
            .flat_map(|r| r.history.iter().map(|run| run.result))
            .collect()
    };
    assert_eq!(results(cx), [RunResult::Running]);
    assert!(send(cx, RoutineAction::Stop { id: id.clone() }).is_ok());
    assert_eq!(results(cx), [RunResult::Stopped]);
    // The late repeat of the first press starts nothing.
    assert_eq!(send(cx, run("x")), Ok(RoutineAnswer::Done));
    assert_eq!(results(cx), [RunResult::Stopped]);
}

#[creso_kit::test]
fn invalid_values_agents_and_accounts_are_refused(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    let refused = |change: fn(&mut RoutineFields)| {
        let mut fields = fields("One");
        change(&mut fields);
        let request = CreateRoutineRequest {
            request_id: String::from("a"),
            confirm_full_auto: true,
            fields,
        };
        let answer = send(cx, RoutineAction::Create(Box::new(request)));
        matches!(answer, Err(RoutineError::Invalid(_)))
    };
    assert!(refused(|f| f.name.clear()));
    assert!(refused(
        |f| f.schedule = json!({"repeat": "hourly", "time": "08:00"})
    ));
    assert!(refused(|f| f.provider = ProviderId::Codex));
    assert!(refused(|f| f.profile_id = Some(String::from("gone"))));
    assert_eq!(desk.routines(cx), Vec::new());
    // A refused form does not count as confirmed.
    assert_eq!(
        send(cx, create("One", "a", false)),
        Err(RoutineError::NeedsConfirmation)
    );
}

#[creso_kit::test]
fn nothing_happens_while_routines_are_off_or_unreadable(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    cx.update(|cx| {
        desk.runner.update(cx, |runner, _| runner.routines = None);
    });
    assert_eq!(
        send(cx, create("One", "a", true)),
        Err(RoutineError::Loading)
    );
    cx.update(|cx| {
        desk.runner.update(cx, |runner, _| {
            runner.error = Some(String::from("Could not read routines.json"));
        });
    });
    assert_eq!(
        send(cx, create("One", "a", true)),
        Err(RoutineError::Unreadable)
    );
    cx.update(|cx| RoutinesHub::apply_setting(false, cx));
    assert_eq!(send(cx, RoutineAction::NewForm), Err(RoutineError::Off));
}

#[creso_kit::test]
fn the_form_of_a_new_routine_has_the_desktop_defaults(cx: &TestAppContext) {
    let _desk = Desk::new(cx);
    let form = match send(cx, RoutineAction::NewForm) {
        Ok(RoutineAnswer::Form(form)) => Some(form),
        _ => None,
    };
    let form = form.as_deref();
    assert_eq!(
        form.map(|f| (f.id.is_none(), f.version.is_none())),
        Some((true, true))
    );
    assert_eq!(form.map(|f| f.full_auto_confirmed), Some(false));
    assert_eq!(form.map(|f| f.fields.catch_up), Some(true));
    let repeat = form.and_then(|f| f.fields.schedule.get("repeat").cloned());
    assert_eq!(repeat, Some(json!("weekdays")));
    let start = form.and_then(|f| f.fields.schedule.get("start").cloned());
    assert_eq!(start, form.map(|f| json!(f.today)));
}

#[creso_kit::test]
fn a_change_that_cannot_be_written_is_not_reported_as_saved(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    let id = saved_id(&send(cx, create("One", "a", true)));
    let path = cx.read(|cx| desk.runner.read(cx).store.routines_path());
    // A folder in the place of the file makes every write fail.
    let blocked = std::fs::remove_file(&path).and_then(|()| std::fs::create_dir(&path));
    assert!(blocked.is_ok(), "{blocked:?}");
    let pause = || RoutineAction::Pause { id: id.clone() };
    assert_eq!(send(cx, pause()), Err(RoutineError::NotSaved));
    assert_eq!(send(cx, pause()), Err(RoutineError::NotSaved));
    let delete = || RoutineAction::Delete { id: id.clone() };
    assert_eq!(send(cx, delete()), Err(RoutineError::NotSaved));
    // Trying again writes what is still missing.
    assert!(std::fs::remove_dir(&path).is_ok());
    assert_eq!(send(cx, delete()), Ok(RoutineAnswer::Done));
    let on_disk = cx.read(|cx| desk.runner.read(cx).store.load_routines().ok());
    assert_eq!(on_disk.map(|r| r.len()), Some(0));
    assert_eq!(send(cx, delete()), Err(RoutineError::Gone));
}

#[creso_kit::test]
fn unreadable_pilot_settings_are_not_replaced_by_a_confirmation(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    let project = cx.read(|cx| desk.runner.read(cx).project.clone());
    let pilot = cx.update(|cx| PilotHub::project(&project, cx));
    cx.update(|cx| pilot.update(cx, |pilot, _| pilot.settings = None));
    let path = cx.read(|cx| pilot.read(cx).store.routines_path());
    let path = path.with_file_name("settings.json");
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, "{ not json"));
    assert!(written.is_ok(), "{written:?}");
    assert_eq!(
        send(cx, create("One", "a", true)),
        Err(RoutineError::Unreadable)
    );
    assert_eq!(
        send(cx, RoutineAction::NewForm),
        Err(RoutineError::Unreadable)
    );
    assert_eq!(desk.routines(cx), Vec::new());
    assert_eq!(
        std::fs::read_to_string(&path).ok().as_deref(),
        Some("{ not json")
    );
}

/// The editor was closed during the run, and its agent went on: a second one must not start next
/// to it.
#[creso_kit::test]
fn a_routine_waits_for_its_agent_that_went_on_without_the_editor(cx: &TestAppContext) {
    let desk = Desk::new(cx);
    let id = saved_id(&send(cx, create("One", "a", true)));
    let leave_run = |chat: &str| {
        cx.update(|cx| {
            desk.runner.update(cx, |runner, _| {
                let mut run = RunRecord::started(1, true);
                run.chat_ids.push(chat.to_owned());
                let mut routines = runner.routines.clone().unwrap_or_default();
                for routine in &mut routines {
                    routine.history = vec![run.clone()];
                }
                settle_interrupted(&mut routines, 2);
                runner.routines = Some(routines);
            });
        });
    };
    let run_now = |request_id: &str| {
        let action = RoutineAction::Run {
            id: id.clone(),
            request_id: request_id.to_owned(),
        };
        send(cx, action)
    };
    let results = || -> Vec<RunResult> {
        let routines = desk.routines(cx);
        let runs = routines.iter().flat_map(|routine| &routine.history);
        runs.map(|run| run.result).collect()
    };
    leave_run(STILL_WORKS);
    assert_eq!(run_now("x"), Err(RoutineError::Running));
    cx.update(|cx| {
        desk.runner
            .update(cx, |runner, cx| runner.start_run(&id, true, cx));
    });
    cx.run_until_parked();
    assert_eq!(results(), [RunResult::Stopped, RunResult::Skipped]);
    // Also after the skipped run, which has no chat.
    assert_eq!(run_now("y"), Err(RoutineError::Running));

    leave_run("ended");
    assert_eq!(run_now("z"), Ok(RoutineAnswer::Done));
    assert_eq!(results(), [RunResult::Stopped, RunResult::Running]);
}
