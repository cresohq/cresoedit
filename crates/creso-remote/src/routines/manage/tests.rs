use creso_agents::ProviderId;
use creso_pilot::routine::calendar::CivilDate;
use creso_pilot::routine::{RoutineFolder, RunRecord};
use serde_json::json;

use super::{
    CreateRoutineRequest, RoutineError, RoutineFields, RoutineReply, routine_id_for_request,
    routine_version,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn fields() -> RoutineFields {
    RoutineFields {
        name: String::from(" Triage "),
        prompt: String::from("Triage new issues\n"),
        schedule: json!({"repeat": "weekdays", "time": "08:00"}),
        provider: ProviderId::Claude,
        profile_id: Some(String::from("work")),
        model: Some(String::new()),
        thinking: None,
        folder: RoutineFolder::Worktree,
        catch_up: false,
    }
}

fn today() -> Result<CivilDate, RoutineError> {
    CivilDate::new(2027, 1, 4).ok_or(RoutineError::Off)
}

#[test]
fn a_routine_is_built_like_on_the_desktop() -> TestResult {
    let routine = fields()
        .into_routine(String::from("r1"), today().map_err(|_| "date")?, 50)
        .map_err(|_| "invalid")?;
    assert_eq!(routine.name, "Triage");
    assert_eq!(routine.prompt, "Triage new issues");
    assert_eq!(routine.schedule.describe(false), "Every weekday at 08:00");
    assert_eq!(routine.schedule.start.to_string(), "2027-01-04");
    assert_eq!(routine.provider.profile_id.as_deref(), Some("work"));
    assert_eq!(routine.provider.model, None);
    assert_eq!(routine.folder, RoutineFolder::Worktree);
    assert!(!routine.catch_up && !routine.paused);
    assert_eq!((routine.created_at, routine.done_until), (50, 50));
    Ok(())
}

#[test]
fn missing_texts_and_bad_schedules_are_refused() {
    let refuse = |change: fn(&mut RoutineFields)| {
        let mut values = fields();
        change(&mut values);
        values
            .into_routine(String::from("r1"), today()?, 0)
            .map(|_| ())
    };
    let message = |result: Result<(), RoutineError>| match result {
        Err(RoutineError::Invalid(problem)) => problem,
        other => format!("{other:?}"),
    };
    assert_eq!(
        message(refuse(|f| f.name = String::from("  "))),
        "Give the routine a name."
    );
    assert_eq!(
        message(refuse(|f| f.prompt.clear())),
        "Write the prompt the agent runs."
    );
    assert!(message(refuse(|f| f.schedule = json!({"repeat": "daily"}))).contains("time"));
}

#[test]
fn the_version_follows_the_values_but_not_the_runs() -> TestResult {
    let mut routine = fields()
        .into_routine(String::from("r1"), today().map_err(|_| "date")?, 0)
        .map_err(|_| "invalid")?;
    let version = routine_version(&routine);
    routine.push_run(RunRecord::started(5, true));
    routine.paused = true;
    routine.reschedule_from(99);
    assert_eq!(routine_version(&routine), version);
    // The form's own values give the same routine again.
    let again = RoutineFields::of(&routine)
        .into_routine(String::from("r1"), today().map_err(|_| "date")?, 0)
        .map_err(|_| "invalid")?;
    assert_eq!(routine_version(&again), version);
    routine.prompt.push('!');
    assert_ne!(routine_version(&routine), version);
    Ok(())
}

#[test]
fn a_request_always_means_the_same_routine() {
    let id = routine_id_for_request("abc");
    assert_eq!(id, routine_id_for_request(" abc "));
    assert_ne!(id, routine_id_for_request("abd"));
    assert!(id.chars().all(|c| c.is_ascii_alphanumeric()), "{id}");
}

#[test]
fn a_create_request_is_flat_json() -> TestResult {
    let request: CreateRoutineRequest = serde_json::from_value(json!({
        "request_id": "abc", "name": "Triage", "prompt": "Go", "provider": "codex",
        "schedule": {"repeat": "daily", "time": "08:00"}, "folder": "project", "catch_up": true
    }))?;
    assert!(!request.confirm_full_auto);
    assert_eq!(request.fields.provider, ProviderId::Codex);
    assert_eq!(request.fields.profile_id, None);
    Ok(())
}

#[test]
fn a_reply_answers_once() {
    let (reply, result) = RoutineReply::new();
    assert_eq!(reply, reply.clone());
    reply.respond(Err(RoutineError::Changed));
    assert_eq!(result.try_recv(), Ok(Err(RoutineError::Changed)));
}
