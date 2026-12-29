//! The form for a routine of another computer, and what its answers change.

use std::path::PathBuf;

use creso_agents::ProviderId;
use creso_kit::{Entity, TestAppContext, VisualTestContext};
use creso_pilot::PilotProvider;
use creso_pilot::routine::RunResult;
use creso_pilot::routine::calendar::CivilDate;
use creso_remote::{RoutineAnswer, RoutineError, RoutineFields, RoutineFormDto, RoutineRunDto};
use jiff::tz::TimeZone;

use super::list::last_run;
use super::{AwayRoutinesView, FullAuto, Refused, fields};
use crate::WindowActions;
use crate::routines::form_host::FormHost as _;

fn form(id: Option<&str>, full_auto_confirmed: bool) -> Option<RoutineFormDto> {
    let today = CivilDate::new(2026, 12, 29)?;
    let provider = PilotProvider::new(ProviderId::Codex);
    let named = |text: &str| id.map_or_else(String::new, |_| text.to_owned());
    Some(RoutineFormDto {
        id: id.map(ToOwned::to_owned),
        version: id.map(|_| String::from("v1")),
        fields: RoutineFields {
            name: named("Triage"),
            prompt: named("Triage new issues"),
            model: Some(String::from("fast")),
            ..RoutineFields::for_new(today, provider)
        },
        today: today.to_string(),
        time_zone: None,
        utc_offset_secs: 0,
        full_auto_confirmed,
    })
}

#[expect(clippy::expect_used, reason = "test setup")]
fn opened(
    dto: Option<RoutineFormDto>,
    cx: &mut TestAppContext,
) -> (Entity<AwayRoutinesView>, &mut VisualTestContext) {
    cx.update(creso_kit::component::init);
    let dto = dto.expect("a date");
    let host = WindowActions::new(|_, _, _| {});
    let project = PathBuf::from("computer://office/home/me/project");
    let (view, cx) = cx.add_window_view(|_, cx| AwayRoutinesView::new(project, host, cx));
    view.update_in(cx, |view, window, cx| view.show_form(dto, window, cx));
    (view, cx)
}

fn answer(
    view: &Entity<AwayRoutinesView>,
    answer: Result<RoutineAnswer, RoutineError>,
    cx: &mut VisualTestContext,
) {
    let answer = answer.map_err(Refused::Routine);
    view.update_in(cx, |view, window, cx| view.saved(answer, window, cx));
    cx.run_until_parked();
}

#[creso_kit::test]
fn an_unchanged_form_describes_the_same_routine(cx: &mut TestAppContext) {
    let dto = form(Some("r1"), true);
    let before = dto.clone().map(|dto| dto.fields);
    let (view, cx) = opened(dto, cx);
    let after = view.read_with(cx, |view, cx| {
        let open = view.form.as_ref()?;
        Some(fields(open.form.collect(cx).ok()?))
    });
    assert!(after.is_some());
    assert_eq!(after, before);
}

#[creso_kit::test]
fn a_new_routine_asks_for_full_auto_once(cx: &mut TestAppContext) {
    let (view, cx) = opened(form(None, false), cx);
    let save = |cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| {
            view.save_form(window, cx);
            let error = view.form.as_ref().and_then(|open| open.form.error.clone());
            (view.confirming, error.is_some())
        })
    };
    assert_eq!(save(cx), (false, true), "without a name it is not saved");
    view.update_in(cx, |view, window, cx| {
        if let Some(open) = &view.form {
            let (name, prompt) = (open.form.name.clone(), open.form.prompt.clone());
            name.update(cx, |name, cx| name.set_value("Triage", window, cx));
            prompt.update(cx, |prompt, cx| prompt.set_value("Go", window, cx));
        }
    });
    assert!(save(cx).0, "the warning comes first");
    view.update_in(cx, |view, window, cx| view.confirm_full_auto(window, cx));
    // Nobody is connected, so the answer is that it did not arrive, and the form stays.
    cx.run_until_parked();
    let kept = view.read_with(cx, |view, _| {
        let open = view.form.as_ref()?;
        let failed = open.form.error.is_some();
        Some((open.full_auto, open.saving, view.confirming, failed))
    });
    assert_eq!(kept, Some((FullAuto::AgreedHere, false, false, true)));
}

#[creso_kit::test]
fn answers_of_the_other_computer_keep_or_close_the_form(cx: &mut TestAppContext) {
    let (view, cx) = opened(form(Some("r1"), true), cx);
    let state = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let open = view.form.as_ref()?;
            Some((open.form.editing.is_some(), open.request_id.clone()))
        })
    };
    let before = state(cx);
    answer(&view, Err(RoutineError::Changed), cx);
    assert_eq!(state(cx), before, "it is still the same routine");
    answer(&view, Err(RoutineError::Running), cx);
    assert_eq!(state(cx), before);
    answer(&view, Err(RoutineError::Gone), cx);
    let gone = state(cx);
    assert_eq!(gone.as_ref().map(|(editing, _)| *editing), Some(false));
    assert_ne!(gone, before, "saving again makes a new routine");
    answer(&view, Err(RoutineError::NeedsConfirmation), cx);
    assert!(view.read_with(cx, |view, _| view.confirming));
    answer(&view, Ok(RoutineAnswer::Done), cx);
    assert_eq!(state(cx), None);
}

#[test]
fn the_last_run_is_on_the_clock_of_the_other_computer() -> Result<(), jiff::Error> {
    // 2026-12-29, 12:00 UTC.
    let now = 1_798_545_600;
    let run = RoutineRunDto {
        result: RunResult::Skipped,
        label: String::from("Skipped"),
        started_at: now,
        finished_at: None,
        detail: String::from("Every provider reached its usage limit"),
        chat_id: None,
        provider: Some(String::from("Codex")),
        scheduled: false,
    };
    assert_eq!(
        last_run(&run, now, &TimeZone::get("Asia/Tokyo")?, false),
        "Today 21:00 · Codex · Run by hand · Every provider reached its usage limit"
    );
    Ok(())
}
