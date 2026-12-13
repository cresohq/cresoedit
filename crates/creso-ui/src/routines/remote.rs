//! Pushes routines to the Remote Companion (read-only there). Runs inside the Companion's
//! existing sync step and only sends a project whose revision changed, so idle routines cost
//! nothing. With Routines off, the Companion is told once and nothing is sent afterwards.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_remote::{RemoteBridge, routine_dto, workspace_id_for_path};
use gpui_kit::App;
use jiff::tz::TimeZone;

use super::RoutinesHub;
use crate::app_state::AppState;

/// What was last sent per project: the runner's revision and the clock format of the words.
pub(crate) type RoutinesSent = HashMap<PathBuf, (u64, bool)>;

fn twelve_hour(cx: &App) -> bool {
    cx.try_global::<AppState>()
        .is_some_and(|state| crate::clock_format::is_12_hour(state.config.clock_format))
}

/// `true` when some project's routines changed since they were last sent, or Routines was
/// turned off after something was sent (read-only, no allocation).
pub(crate) fn needs_sync(sent: &RoutinesSent, cx: &App) -> bool {
    if !RoutinesHub::enabled(cx) {
        return !sent.is_empty();
    }
    let twelve = twelve_hour(cx);
    RoutinesHub::projects(cx).any(|(project, entity)| {
        let runner = entity.read(cx);
        runner.routines.is_some() && sent.get(project) != Some(&(runner.revision, twelve))
    })
}

/// Sends changed routines; tells the Companion when Routines was turned off.
pub(crate) fn sync(bridge: &RemoteBridge, sent: &mut RoutinesSent, cx: &App) {
    if !RoutinesHub::enabled(cx) {
        for project in sent.keys() {
            bridge.sync_routines(&workspace_id_for_path(project), None);
        }
        sent.clear();
        return;
    }
    let twelve = twelve_hour(cx);
    let tz = TimeZone::system();
    for (project, entity) in RoutinesHub::projects(cx) {
        let runner = entity.read(cx);
        let Some(routines) = runner.routines.as_deref() else {
            continue;
        };
        let key = (runner.revision, twelve);
        if sent.get(project) == Some(&key) {
            continue;
        }
        sent.insert(project.clone(), key);
        let dtos = routines
            .iter()
            .map(|routine| {
                routine_dto(
                    routine,
                    routine.schedule.describe(twelve),
                    routine.next_run(&tz),
                )
            })
            .collect();
        bridge.sync_routines(&workspace_id_for_path(project), Some(dtos));
    }
}
