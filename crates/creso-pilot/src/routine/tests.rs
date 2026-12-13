use creso_agents::ProviderId;
use jiff::tz::TimeZone;

use super::calendar::{CivilDate, TimeOfDay};
use super::next_run::{DuePlan, local_instant};
use super::schedule::{QuickRepeat, Schedule};
use super::{
    MAX_HISTORY, Routine, RoutineFolder, RunRecord, RunResult, earliest_next_run, new_routine_id,
    settle_interrupted,
};
use crate::settings::PilotProvider;
use crate::store::PilotStore;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn routine(id: &str, start: CivilDate, hour: u8) -> Routine {
    Routine {
        id: id.to_owned(),
        name: format!("Routine {id}"),
        prompt: String::from("Triage new issues"),
        schedule: Schedule::quick(QuickRepeat::Daily, start, TimeOfDay { hour, minute: 0 }),
        provider: PilotProvider::new(ProviderId::Claude),
        folder: RoutineFolder::Project,
        catch_up: true,
        paused: false,
        created_at: 0,
        done_until: start.epoch_day() * 86_400,
        scheduled_runs: 0,
        history: Vec::new(),
    }
}

fn start() -> Result<CivilDate, String> {
    CivilDate::new(2027, 1, 1).ok_or_else(|| String::from("date"))
}

#[test]
fn paused_routines_do_not_run() -> TestResult {
    let tz = TimeZone::UTC;
    let mut routine = routine("a", start()?, 8);
    let noon = start()?.epoch_day() * 86_400 + 12 * 3_600;
    assert!(matches!(routine.plan(&tz, noon), DuePlan::Run { .. }));
    routine.paused = true;
    assert_eq!(routine.plan(&tz, noon), DuePlan::Wait(None));
    assert_eq!(routine.next_run(&tz), None);
    // Resuming does not catch up on the paused time.
    routine.paused = false;
    routine.reschedule_from(noon);
    assert!(matches!(routine.plan(&tz, noon), DuePlan::Wait(Some(_))));
    Ok(())
}

#[test]
fn the_earliest_routine_decides_the_timer() -> TestResult {
    let tz = TimeZone::UTC;
    let day = start()?;
    let routines = [routine("a", day, 10), routine("b", day, 8)];
    let eight = local_instant(day, TimeOfDay { hour: 8, minute: 0 }, &tz);
    assert_eq!(earliest_next_run(&routines, &tz), eight);
    assert_eq!(earliest_next_run(&[], &tz), None);
    Ok(())
}

#[test]
fn history_keeps_the_newest_runs() -> TestResult {
    let mut routine = routine("a", start()?, 8);
    for index in 0..30 {
        let mut run = RunRecord::started(index, true);
        run.result = RunResult::Done;
        run.chat_ids.push(format!("chat-{index}"));
        routine.push_run(run);
    }
    assert_eq!(routine.history.len(), MAX_HISTORY);
    assert_eq!(routine.chat_ids().next(), Some("chat-29"));
    assert!(!routine.is_running());
    routine.push_run(RunRecord::started(31, false));
    assert!(routine.is_running());
    Ok(())
}

#[test]
fn runs_cut_off_by_quitting_are_stopped() -> TestResult {
    let mut routines = vec![routine("a", start()?, 8), routine("b", start()?, 8)];
    if let Some(first) = routines.first_mut() {
        first.push_run(RunRecord::started(10, true));
    }
    assert!(settle_interrupted(&mut routines, 99));
    let run = routines
        .first()
        .and_then(Routine::last_run)
        .ok_or("no run")?;
    assert_eq!(run.result, RunResult::Stopped);
    assert_eq!(run.finished_at, Some(99));
    assert!(!settle_interrupted(&mut routines, 100));
    Ok(())
}

#[test]
fn ids_are_unique() {
    let first = new_routine_id(255, []);
    assert_eq!(first, "rff");
    assert_eq!(new_routine_id(255, [first.as_str()]), "r100");
}

#[test]
fn routines_survive_a_restart() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = PilotStore::in_base(dir.path(), std::path::Path::new("/work/project"));
    assert_eq!(store.load_routines()?, Vec::new());
    let mut saved = routine("a", start()?, 8);
    saved.push_run(RunRecord::skipped(5, true, String::from("missed")));
    store.save_routines(std::slice::from_ref(&saved))?;
    assert_eq!(store.load_routines()?, vec![saved]);
    assert!(store.routine_worktree("a").ends_with("routine-worktrees/a"));
    Ok(())
}

#[test]
fn older_files_get_defaults() -> TestResult {
    let json = r#"{"id":"a","name":"n","prompt":"p",
        "schedule":{"every":1,"unit":"days","time":{"hour":8,"minute":0},
                    "start":{"year":2027,"month":1,"day":1}},
        "provider":{"provider":"claude"},"created_at":0,"done_until":0}"#;
    let routine: Routine = serde_json::from_str(json)?;
    assert!(routine.catch_up);
    assert!(!routine.paused);
    assert_eq!(routine.folder, RoutineFolder::Project);
    Ok(())
}
