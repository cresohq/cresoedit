//! Whether Creso Pilot or a routine works in any project, for keeping the computer awake.

use std::path::{Path, PathBuf};

use creso_kit::{App, Subscription};
use creso_pilot::FleetMode;
use creso_pilot::routine::Routine;

use crate::pilot::{PilotHub, PilotProject};
use crate::routines::{RoutineProject, RoutinesHub};

impl PilotProject {
    /// `true` while the Pilot is on (also while it waits, for example for a usage limit), or
    /// still finishes runs. A paused Pilot without runs does nothing.
    fn is_working(&self) -> bool {
        self.fleet.mode() == FleetMode::Running || !self.fleet.runs().is_empty()
    }
}

impl RoutineProject {
    fn is_working(&self) -> bool {
        self.loaded_routines()
            .is_some_and(|routines| routines.iter().any(Routine::is_running))
    }
}

/// Whether Creso Pilot or a routine works in any project.
pub fn is_working(cx: &App) -> bool {
    PilotHub::projects(cx).any(|pilot| pilot.read(cx).is_working())
        || RoutinesHub::projects(cx).any(|(_, routines)| routines.read(cx).is_working())
}

/// Whether Creso Pilot and the routines of `project` do nothing and have everything saved, so
/// [`unload`] interrupts and loses nothing.
pub fn can_unload(project: &Path, cx: &App) -> bool {
    let pilot_busy = PilotHub::get(project, cx).is_some_and(|pilot| {
        let pilot = pilot.read(cx);
        pilot.is_working() || pilot.has_unsaved_changes()
    });
    let routines_busy = RoutinesHub::get(project, cx).is_some_and(|routines| {
        let routines = routines.read(cx);
        routines.is_working() || routines.has_unsaved_changes()
    });
    !pilot_busy && !routines_busy
}

/// Forgets the runners of `project`, whose folder is about to be renamed.
pub fn unload(project: &Path, cx: &mut App) {
    PilotHub::forget(project, cx);
    RoutinesHub::forget(project, cx);
}

/// The projects with a Creso Pilot or routine runner.
pub fn loaded_projects(cx: &App) -> Vec<PathBuf> {
    PilotHub::loaded_paths(cx)
        .chain(RoutinesHub::projects(cx).map(|(path, _)| path))
        .cloned()
        .collect()
}

/// How many routines of `project` run right now.
pub fn running_routines(project: &Path, cx: &App) -> usize {
    RoutinesHub::get(project, cx).map_or(0, |routines| {
        routines
            .read(cx)
            .loaded_routines()
            .map_or(0, |list| list.iter().filter(|r| r.is_running()).count())
    })
}

/// Whether the routines of `project` are loaded, so they run on time.
pub fn has_routines(project: &Path, cx: &App) -> bool {
    RoutinesHub::get(project, cx).is_some()
}

/// Loads the routines of `project` again after [`unload`], also without a window.
pub fn reload_routines(project: &Path, cx: &mut App) {
    RoutinesHub::project(project, cx);
}

/// Calls `changed` when a runner that exists now changes, and `runners_changed` when one is added
/// or removed (this must be called again then).
pub fn observe(
    cx: &mut App,
    changed: fn(&mut App),
    runners_changed: fn(&mut App),
) -> Vec<Subscription> {
    let pilots: Vec<_> = PilotHub::projects(cx).cloned().collect();
    let routines: Vec<_> = RoutinesHub::projects(cx)
        .map(|(_, project)| project.clone())
        .collect();
    let mut subscriptions = vec![
        cx.observe_global::<PilotHub>(runners_changed),
        cx.observe_global::<RoutinesHub>(runners_changed),
    ];
    for pilot in &pilots {
        subscriptions.push(cx.observe(pilot, move |_, cx| changed(cx)));
    }
    for project in &routines {
        subscriptions.push(cx.observe(project, move |_, cx| changed(cx)));
    }
    subscriptions
}

#[cfg(test)]
mod tests;
