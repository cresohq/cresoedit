//! Pushes Pilot overviews to the Remote Companion. Runs inside the Companion's existing sync
//! step and only sends a project whose Pilot revision changed, so an idle Pilot costs nothing.

use std::collections::HashMap;
use std::path::PathBuf;

use std::path::Path;

use creso_pilot::PilotEvent;
use creso_remote::{
    PilotControl, PilotCurrentSource, PilotSource, RemoteBridge, pilot_status_dto,
    workspace_id_for_path,
};
use gpui_kit::App;

use super::PilotHub;
use crate::agent_registry::AgentRegistry;
use crate::pull_requests::gh_status::SharedGhStatus;

/// While a Companion client is connected, loads the Pilot of every open project (settings only,
/// once) so the phone can show and start it after an app restart too.
pub(crate) fn ensure_projects(cx: &mut App) {
    let missing: Vec<PathBuf> =
        cx.try_global::<AgentRegistry>()
            .map_or_else(Vec::new, |registry| {
                // Collecting an empty iterator does not allocate, so idle ticks stay free.
                registry
                    .workspaces
                    .keys()
                    .filter(|path| PilotHub::get(path, cx).is_none())
                    .cloned()
                    .collect()
            });
    if missing.is_empty() {
        return;
    }
    if SharedGhStatus::cached(cx).is_none() {
        SharedGhStatus::refresh(cx).detach();
    }
    for path in missing {
        let pilot = PilotHub::project(&path, cx);
        pilot.update(cx, |pilot, cx| pilot.ensure_loaded(cx));
    }
}

/// Applies a Pilot button pressed in the Companion.
pub(crate) fn handle_control(project: &Path, action: PilotControl, cx: &mut App) {
    let Some(pilot) = PilotHub::get(project, cx) else {
        return;
    };
    pilot.update(cx, |pilot, cx| match action {
        PilotControl::Play => {
            if let Some(blocker) = pilot.remote_start_blocker(cx) {
                tracing::info!(blocker, "Companion could not start Creso Pilot");
                return;
            }
            pilot.dispatch(PilotEvent::Play, cx);
        }
        PilotControl::Pause => pilot.dispatch(PilotEvent::Pause, cx),
        PilotControl::Stop => pilot.dispatch(PilotEvent::Stop, cx),
    });
}

/// `true` when some Pilot changed since it was last sent (read-only, no allocation).
pub(crate) fn needs_sync(revisions: &HashMap<PathBuf, u64>, cx: &App) -> bool {
    cx.try_global::<PilotHub>().is_some_and(|hub| {
        hub.projects
            .iter()
            .any(|(project, entity)| revisions.get(project) != Some(&entity.read(cx).revision))
    })
}

/// Sends changed Pilot overviews; `revisions` remembers what was sent per project.
pub(crate) fn sync_pilots(bridge: &RemoteBridge, revisions: &mut HashMap<PathBuf, u64>, cx: &App) {
    let Some(hub) = cx.try_global::<PilotHub>() else {
        return;
    };
    for (project, entity) in &hub.projects {
        let pilot = entity.read(cx);
        // Cheap revision check: an unchanged Pilot allocates and sends nothing.
        if revisions.get(project) == Some(&pilot.revision) {
            continue;
        }
        revisions.insert(project.clone(), pilot.revision);
        let current = pilot.current.as_ref().map(|run| PilotCurrentSource {
            issue: &run.issue,
            provider: run.provider,
            started_at: run.started_at,
            chat_id: run.chat_id.as_deref(),
        });
        let blocker = pilot.remote_start_blocker(cx);
        let dto = pilot_status_dto(&PilotSource {
            state: pilot.state,
            current,
            retry_at: pilot.retry_at,
            queue: &pilot.queue,
            results: &pilot.results,
            manual_tests: &pilot.manual_tests,
            start_blocker: blocker,
            finished: pilot.finished_count,
        });
        let name = project
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        bridge.sync_pilot(&workspace_id_for_path(project), &name, dto);
    }
}
