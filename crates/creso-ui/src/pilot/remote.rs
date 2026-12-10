//! Pushes Pilot overviews to the Remote Companion. Runs inside the Companion's existing sync
//! step and only sends a project whose [`PilotSyncKey`] changed, so an idle Pilot costs nothing.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_github::GhStatus;
use creso_pilot::PilotEvent;
use creso_remote::{
    PilotControl, PilotCurrentSource, PilotSource, RemoteBridge, pilot_status_dto, queue_is_stale,
    workspace_id_for_path,
};
use gpui_kit::{App, Entity};

use super::PilotHub;
use super::project::{PilotProject, now_secs};
use crate::agent_registry::AgentRegistry;
use crate::pull_requests::gh_status::SharedGhStatus;

/// What a sent Pilot overview was built from: the Pilot's revision, and whether `gh` was ready
/// (`None` = not detected yet). `gh` lives outside the Pilot entity but decides the start
/// blocker, so a finished detection sends the overview again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PilotSyncKey {
    revision: u64,
    gh_ready: Option<bool>,
}

/// `gh` readiness for [`PilotSyncKey`] (read once per sync, no allocation).
fn gh_ready(cx: &App) -> Option<bool> {
    SharedGhStatus::cached(cx).map(GhStatus::is_ready)
}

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
    match action {
        PilotControl::Play => pilot.update(cx, |pilot, cx| {
            if let Some(blocker) = pilot.remote_start_blocker(cx) {
                tracing::info!(blocker, "Companion could not start Creso Pilot");
                return;
            }
            pilot.dispatch(PilotEvent::Play, cx);
        }),
        PilotControl::Pause => pilot.update(cx, |pilot, cx| pilot.dispatch(PilotEvent::Pause, cx)),
        PilotControl::Stop => pilot.update(cx, |pilot, cx| pilot.dispatch(PilotEvent::Stop, cx)),
        PilotControl::Refresh => refresh_queue(&pilot, cx),
        PilotControl::RefreshIfStale => {
            if queue_is_stale(pilot.read(cx).queue_loaded_at, now_secs()) {
                refresh_queue(&pilot, cx);
            }
        }
    }
}

/// Reloads the queue for the Companion. When `gh` was not ready it is detected again first, so
/// signing in after an error is picked up without the desktop.
fn refresh_queue(pilot: &Entity<PilotProject>, cx: &mut App) {
    if gh_ready(cx) == Some(true) {
        pilot.update(cx, PilotProject::refresh_for_remote);
        return;
    }
    let detect = SharedGhStatus::refresh(cx);
    let pilot = pilot.downgrade();
    cx.spawn(async move |cx| {
        detect.await;
        let _ = pilot.update(cx, PilotProject::refresh_for_remote);
    })
    .detach();
}

/// `true` when some Pilot changed since it was last sent (read-only, no allocation).
pub(crate) fn needs_sync(sent: &HashMap<PathBuf, PilotSyncKey>, cx: &App) -> bool {
    let gh_ready = gh_ready(cx);
    cx.try_global::<PilotHub>().is_some_and(|hub| {
        hub.projects.iter().any(|(project, entity)| {
            let key = PilotSyncKey {
                revision: entity.read(cx).revision,
                gh_ready,
            };
            sent.get(project) != Some(&key)
        })
    })
}

/// Sends changed Pilot overviews; `sent` remembers what each project's overview was built from.
pub(crate) fn sync_pilots(
    bridge: &RemoteBridge,
    sent: &mut HashMap<PathBuf, PilotSyncKey>,
    cx: &App,
) {
    let Some(hub) = cx.try_global::<PilotHub>() else {
        return;
    };
    let gh_ready = gh_ready(cx);
    for (project, entity) in &hub.projects {
        let pilot = entity.read(cx);
        let key = PilotSyncKey {
            revision: pilot.revision,
            gh_ready,
        };
        // Cheap key check: an unchanged Pilot allocates and sends nothing.
        if sent.get(project) == Some(&key) {
            continue;
        }
        sent.insert(project.clone(), key);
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
            queue_loading: pilot.queue_loading,
            queue_loaded_at: pilot.queue_loaded_at,
            error: pilot.error.as_deref(),
        });
        let name = project
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        bridge.sync_pilot(&workspace_id_for_path(project), &name, dto);
    }
}
