//! Pushes Pilot overviews to the Remote Companion. Runs inside the Companion's existing sync
//! step and only sends a project whose [`PilotSyncKey`] changed, so an idle Pilot costs nothing.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_core::clock::unix_secs;
use creso_github::GhStatus;
use creso_kit::{App, Entity};
use creso_pilot::FleetEvent;
use creso_remote::{
    PilotControl, PilotRunSource, PilotSource, RemoteBridge, pilot_status_dto, queue_is_stale,
    workspace_id_for_path,
};

use super::PilotHub;
use super::project::PilotProject;
use crate::automation;
use creso_ui_shared::gh_status::SharedGhStatus;

/// The Pilot revision, `gh` readiness, and Creso Pilot setting of a sent overview.
///
/// Finishing detection of `gh` can change the start blocker without changing the Pilot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PilotSyncKey {
    revision: u64,
    gh_ready: Option<bool>,
    enabled: bool,
}

/// `gh` readiness for [`PilotSyncKey`] (read once per sync, no allocation).
fn gh_ready(cx: &App) -> Option<bool> {
    SharedGhStatus::cached(cx).map(GhStatus::is_ready)
}

/// While a Companion client is connected, loads the Pilot of every open project (settings only,
/// once) so the phone can show and start it after an app restart too.
pub fn ensure_projects(cx: &mut App) {
    if !PilotHub::enabled(cx) {
        return;
    }
    let mut missing = Vec::new();
    if let Some(host) = automation::host(cx) {
        host.for_each_project(cx, &mut |path| {
            if PilotHub::get(path, cx).is_none() {
                missing.push(path.to_path_buf());
            }
        });
    }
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
pub fn handle_control(project: &Path, action: PilotControl, cx: &mut App) {
    let Some(pilot) = PilotHub::get(project, cx) else {
        return;
    };
    let starts_work = matches!(
        action,
        PilotControl::Play | PilotControl::Refresh | PilotControl::RefreshIfStale
    );
    if starts_work && !PilotHub::enabled(cx) {
        return;
    }
    match action {
        PilotControl::Play => pilot.update(cx, |pilot, cx| {
            if let Some(blocker) = pilot.remote_start_blocker(cx) {
                tracing::info!(blocker, "Companion could not start Creso Pilot");
                return;
            }
            pilot.dispatch(FleetEvent::Play, cx);
        }),
        PilotControl::Pause => pilot.update(cx, |pilot, cx| pilot.dispatch(FleetEvent::Pause, cx)),
        PilotControl::Stop => pilot.update(cx, |pilot, cx| pilot.dispatch(FleetEvent::Stop, cx)),
        PilotControl::StopIssue { issue } => pilot.update(cx, |pilot, cx| {
            pilot.dispatch(FleetEvent::StopIssue(issue), cx);
        }),
        PilotControl::Refresh => refresh_queue(&pilot, cx),
        PilotControl::RefreshIfStale => {
            if queue_is_stale(pilot.read(cx).queue_loaded_at, unix_secs()) {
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
pub fn needs_sync(
    sent: &HashMap<PathBuf, PilotSyncKey, impl std::hash::BuildHasher>,
    cx: &App,
) -> bool {
    let gh_ready = gh_ready(cx);
    let enabled = PilotHub::enabled(cx);
    cx.try_global::<PilotHub>().is_some_and(|hub| {
        hub.projects.iter().any(|(project, entity)| {
            // Off: only a project the Companion already shows learns that it cannot start.
            if !enabled && !sent.contains_key(project) {
                return false;
            }
            let key = PilotSyncKey {
                revision: entity.read(cx).revision,
                gh_ready,
                enabled,
            };
            sent.get(project) != Some(&key)
        })
    })
}

/// Sends changed Pilot overviews; `sent` remembers what each project's overview was built from.
pub fn sync_pilots(
    bridge: &RemoteBridge,
    sent: &mut HashMap<PathBuf, PilotSyncKey, impl std::hash::BuildHasher>,
    cx: &App,
) {
    let Some(hub) = cx.try_global::<PilotHub>() else {
        return;
    };
    let gh_ready = gh_ready(cx);
    let enabled = PilotHub::enabled(cx);
    for (project, entity) in &hub.projects {
        if !enabled && !sent.contains_key(project) {
            continue;
        }
        let pilot = entity.read(cx);
        let key = PilotSyncKey {
            revision: pilot.revision,
            gh_ready,
            enabled,
        };
        // Cheap key check: an unchanged Pilot allocates and sends nothing.
        if sent.get(project) == Some(&key) {
            continue;
        }
        sent.insert(project.clone(), key);
        let runs: Vec<PilotRunSource<'_>> = pilot
            .runs
            .iter()
            .filter_map(|(issue, run)| {
                let state = pilot.fleet.run(*issue)?;
                Some(PilotRunSource {
                    issue: &run.issue,
                    slot: run.slot,
                    step: state.step,
                    retry_at: pilot.retry_due.at(*issue),
                    provider: run.provider,
                    started_at: run.started_at,
                    chat_id: run.chat_id.as_deref(),
                })
            })
            .collect();
        let blocker = pilot.remote_start_blocker(cx);
        let dto = pilot_status_dto(&PilotSource {
            mode: pilot.fleet.mode(),
            label: pilot.fleet.label(),
            runs: &runs,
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
