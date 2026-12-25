//! Whether Creso Pilot or a routine works in any project, for keeping the computer awake.

use creso_pilot::FleetMode;
use creso_pilot::routine::Routine;
use gpui_kit::{App, Subscription};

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
