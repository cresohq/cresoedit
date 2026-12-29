//! The desktop's edit form while the same routine is changed elsewhere.

use std::path::{Path, PathBuf};

use creso_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use creso_pilot::routine::Routine;
use creso_pilot::{PilotSettings, PilotStore};
use tempfile::TempDir;

use super::RoutinesView;
use crate::WindowActions;
use crate::pilot::PilotHub;
use crate::routines::RoutineProject;
use crate::routines::form_host::FormHost as _;

const PROJECT: &str = "/tmp/creso-routines-view-test";

fn routine(name: &str) -> Option<Routine> {
    let json = serde_json::json!({
        "id": "r1", "name": name, "prompt": "Go", "created_at": 1, "done_until": 1,
        "schedule": creso_pilot::routine::schedule::Schedule::quick(
            creso_pilot::routine::schedule::QuickRepeat::Daily,
            creso_pilot::routine::calendar::CivilDate::new(2026, 12, 20)?,
            creso_pilot::routine::calendar::TimeOfDay::default(),
        ),
        "provider": creso_pilot::PilotProvider::new(creso_agents::ProviderId::Claude),
    });
    serde_json::from_value(json).ok()
}

/// The view of a project with one routine, whose edit form is open.
#[expect(clippy::expect_used, reason = "test setup")]
fn editing(cx: &mut TestAppContext) -> (Entity<RoutinesView>, &mut VisualTestContext, TempDir) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = PilotStore::in_base(dir.path(), Path::new(PROJECT));
    cx.update(creso_kit::component::init);
    let project = cx.update(|cx| {
        PilotHub::project(Path::new(PROJECT), cx).update(cx, |pilot, _| {
            pilot.store = store.clone();
            pilot.settings = Some(PilotSettings {
                full_auto_confirmed: true,
                ..PilotSettings::default()
            });
        });
        cx.new(|_| {
            let mut project = RoutineProject::new(PathBuf::from(PROJECT));
            project.store = store;
            project.routines = Some(routine("Mine").into_iter().collect());
            project
        })
    });
    let host = WindowActions::new(|_, _, _| {});
    let (view, cx) = cx.add_window_view(|_, cx| RoutinesView::new(project, host, cx));
    view.update_in(cx, |view, window, cx| {
        view.open_form(Some("r1"), window, cx);
    });
    (view, cx, dir)
}

fn save(view: &Entity<RoutinesView>, cx: &mut VisualTestContext) -> Option<String> {
    view.update_in(cx, |view, window, cx| {
        view.save_form(window, cx);
        view.form.as_ref().and_then(|form| form.error.clone())
    })
}

fn names(view: &Entity<RoutinesView>, cx: &VisualTestContext) -> Vec<String> {
    let routines = view.read_with(cx, |view, cx| view.project.read(cx).routines.clone());
    routines.into_iter().flatten().map(|r| r.name).collect()
}

#[creso_kit::test]
fn a_change_from_elsewhere_is_replaced_only_when_saved_again(cx: &mut TestAppContext) {
    let (view, cx, _dir) = editing(cx);
    let project = view.read_with(cx, |view, _| view.project.clone());
    project.update(cx, |project, cx| {
        if let Some(changed) = routine("From the phone") {
            project.upsert(changed, cx);
        }
    });
    assert!(save(&view, cx).is_some());
    assert_eq!(names(&view, cx), ["From the phone"]);
    assert_eq!(save(&view, cx), None);
    assert_eq!(names(&view, cx), ["Mine"]);
}

#[creso_kit::test]
fn a_routine_deleted_elsewhere_comes_back_only_when_saved_again(cx: &mut TestAppContext) {
    let (view, cx, _dir) = editing(cx);
    let project = view.read_with(cx, |view, _| view.project.clone());
    project.update(cx, |project, cx| project.remove("r1", cx));
    assert!(save(&view, cx).is_some());
    assert_eq!(names(&view, cx), Vec::<String>::new());
    assert_eq!(save(&view, cx), None);
    assert_eq!(names(&view, cx), ["Mine"]);
}

#[creso_kit::test]
fn an_edit_nobody_interfered_with_is_saved_at_once(cx: &mut TestAppContext) {
    let (view, cx, _dir) = editing(cx);
    let project = view.read_with(cx, |view, _| view.project.clone());
    // Pausing changes nothing the form edits.
    project.update(cx, |project, cx| project.set_paused("r1", true, cx));
    assert_eq!(save(&view, cx), None);
    assert!(view.read_with(cx, |view, _| view.form.is_none()));
}
