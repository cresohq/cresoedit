//! Routines in the UI: saved prompts an agent runs on a schedule, each run in a new chat.
//!
//! Everything exists only while the Routines setting is on: the [`RoutinesHub`] global with one
//! [`RoutineProject`] per open project, and **one** shared timer that sleeps until the earliest
//! next run of all projects (capped, so a computer waking from sleep is noticed). With the
//! setting off there is no hub, no timer, and nothing is read in `render`; with it on and no
//! routine due, there is still no timer.

mod away;
mod describe;
mod form;
mod form_fields;
mod form_host;
mod form_render;
pub(crate) mod format;
mod list_render;
pub(crate) mod project;
mod provider_render;
mod recent;
pub mod remote;
pub mod remote_edit;
mod runner;
mod view;
mod worktree;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::clock::unix_secs_signed;
use creso_kit::{App, AppContext as _, BorrowAppContext, Entity, Global, Task};

use crate::automation;
pub use away::AwayRoutinesView;
use creso_core::canonicalize_project_path;
pub use project::RoutineProject;
pub use view::RoutinesView;

/// Longest the shared timer sleeps before it looks at the clock again. Timers do not count time
/// while the computer sleeps, so runs that came due meanwhile are found within this interval.
const MAX_SLEEP_SECS: i64 = 10 * 60;

/// Routine runners by project. Only exists while the Routines setting is on.
#[derive(Default)]
pub struct RoutinesHub {
    projects: HashMap<PathBuf, Entity<RoutineProject>>,
    /// The shared timer, while some routine has a next run.
    timer: Option<Task<()>>,
    /// Unix seconds the timer wakes for.
    armed_for: Option<i64>,
}

impl std::fmt::Debug for RoutinesHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoutinesHub")
            .field("projects", &self.projects)
            .field("armed_for", &self.armed_for)
            .finish_non_exhaustive()
    }
}

impl Global for RoutinesHub {}

impl RoutinesHub {
    /// `true` while the Routines setting is on.
    pub(crate) fn enabled(cx: &App) -> bool {
        cx.has_global::<Self>()
    }

    /// Applies the Routines setting (at startup and whenever it changes). Turning it on loads
    /// the routines of every open project; turning it off stops the timer and keeps the
    /// routines on disk.
    pub fn apply_setting(enabled: bool, cx: &mut App) {
        match (enabled, Self::enabled(cx)) {
            (true, false) => {
                cx.set_global(Self::default());
                for project in open_projects(cx) {
                    Self::project(&project, cx);
                }
            }
            (false, true) => {
                let hub = cx.remove_global::<Self>();
                for project in hub.projects.values() {
                    project.update(cx, RoutineProject::shut_down);
                }
            }
            _ => {}
        }
    }

    /// Loads `project`'s routines when it opens in a window (only while Routines is on). A
    /// project opened again runs what came due while it was closed.
    pub fn project_opened(project: &Path, cx: &mut App) {
        if let Some(existing) = Self::get(project, cx) {
            existing.update(cx, RoutineProject::run_due);
        } else if Self::enabled(cx) {
            Self::project(project, cx);
        }
    }

    /// The project's runner, created and loaded on first use; `None` while Routines is off.
    pub fn project(project: &Path, cx: &mut App) -> Option<Entity<RoutineProject>> {
        if !Self::enabled(cx) {
            return None;
        }
        let project = canonicalize_project_path(project);
        if let Some(existing) = Self::get(&project, cx) {
            return Some(existing);
        }
        let entity = cx.new(|_| RoutineProject::new(project.clone()));
        cx.update_global::<Self, _>(|hub, _| {
            hub.projects.insert(project, entity.clone());
        });
        entity.update(cx, RoutineProject::load);
        Some(entity)
    }

    /// The project's runner if it exists.
    pub fn get(project: &Path, cx: &App) -> Option<Entity<RoutineProject>> {
        cx.try_global::<Self>()?
            .projects
            .get(&canonicalize_project_path(project))
            .cloned()
    }

    /// Forgets the project's runner, because its folder is about to be renamed. Only after
    /// [`crate::activity::can_unload`] said so.
    pub(crate) fn forget(project: &Path, cx: &mut App) {
        if Self::get(project, cx).is_none() {
            return;
        }
        cx.update_global::<Self, _>(|hub, _| {
            hub.projects.remove(&canonicalize_project_path(project));
        });
        Self::reschedule(cx);
    }

    /// All runners (remote sync).
    pub(crate) fn projects(cx: &App) -> impl Iterator<Item = (&PathBuf, &Entity<RoutineProject>)> {
        cx.try_global::<Self>()
            .into_iter()
            .flat_map(|hub| hub.projects.iter())
    }

    /// Arms the shared timer for the earliest time any project needs it. Must not run while a
    /// runner is being updated (it reads them all): runners defer it.
    pub(crate) fn reschedule(cx: &mut App) {
        let Some(hub) = cx.try_global::<Self>() else {
            return;
        };
        let earliest = hub
            .projects
            .values()
            .filter_map(|project| project.read(cx).next_wake)
            .min();
        if earliest == hub.armed_for && (hub.timer.is_some() || earliest.is_none()) {
            return;
        }
        let timer = earliest.map(|at| {
            let wait = wait_until(at, unix_secs_signed());
            tracing::debug!(at, wait_secs = wait.as_secs(), "Routines timer armed");
            cx.spawn(async move |cx| {
                cx.background_executor().timer(wait).await;
                cx.update(Self::tick);
            })
        });
        cx.update_global::<Self, _>(|hub, _| {
            hub.armed_for = earliest;
            hub.timer = timer;
        });
    }

    /// The timer fired: runs what is due everywhere, then arms the timer again.
    fn tick(cx: &mut App) {
        let Some(hub) = cx.try_global::<Self>() else {
            return;
        };
        let projects: Vec<Entity<RoutineProject>> = hub.projects.values().cloned().collect();
        cx.update_global::<Self, _>(|hub, _| hub.armed_for = None);
        for project in projects {
            project.update(cx, RoutineProject::run_due);
        }
        // The old timer task ends with this call; dropping it here is fine.
        cx.update_global::<Self, _>(|hub, _| hub.timer = None);
        Self::reschedule(cx);
    }
}

/// Projects open in CresoEdit (in a window, or pinned for the Remote Companion).
fn open_projects(cx: &App) -> Vec<PathBuf> {
    let mut projects = Vec::new();
    if let Some(host) = automation::host(cx) {
        host.for_each_project(cx, &mut |path| projects.push(path.to_path_buf()));
    }
    projects
}

/// How long the timer sleeps to wake at `at` (Unix seconds): at least a second, at most
/// [`MAX_SLEEP_SECS`].
fn wait_until(at: i64, now: i64) -> Duration {
    let secs = at.saturating_sub(now).clamp(1, MAX_SLEEP_SECS);
    Duration::from_secs(u64::try_from(secs).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{MAX_SLEEP_SECS, wait_until};

    #[test]
    fn the_timer_sleeps_until_the_run_but_wakes_up_now_and_then() {
        assert_eq!(wait_until(1_060, 1_000), Duration::from_secs(60));
        assert_eq!(wait_until(900, 1_000), Duration::from_secs(1));
        let cap = Duration::from_secs(u64::try_from(MAX_SLEEP_SECS).unwrap_or(0));
        assert_eq!(wait_until(100_000, 1_000), cap);
    }
}
