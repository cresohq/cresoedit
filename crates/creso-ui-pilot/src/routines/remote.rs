//! Pushes read-only routines to the Remote Companion.
//!
//! The Companion's sync step sends changed projects only and reports when Routines turns off.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_kit::App;
use creso_remote::{RemoteBridge, routine_dto, workspace_id_for_path};
use jiff::tz::TimeZone;

use super::RoutinesHub;

/// What was last sent per project: the runner's revision and the clock format of the words.
pub type RoutinesSent = HashMap<PathBuf, (u64, bool)>;

/// `true` when some project's routines changed since they were last sent, or Routines was
/// turned off after something was sent (read-only, no allocation).
pub fn needs_sync(sent: &RoutinesSent, twelve_hour: fn(&App) -> bool, cx: &App) -> bool {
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
pub fn sync(
    bridge: &RemoteBridge,
    sent: &mut RoutinesSent,
    twelve_hour: fn(&App) -> bool,
    cx: &App,
) {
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
