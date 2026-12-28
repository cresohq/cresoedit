//! Small sidebar indicator shown while the Pilot runs or is paused. Reads only its own pilot
//! entity (never the workspace) and draws nothing while the Pilot is idle.

use creso_ui_shared::render_span;
use std::path::Path;

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div,
};
use creso_pilot::{FleetMode, RunStep};

use super::{Follow, PilotHub, PilotProject};
use crate::{WindowAction, WindowActions};

#[derive(Debug)]
pub struct PilotIndicator {
    host: WindowActions,
    pilot: Option<(Entity<PilotProject>, Subscription)>,
    /// Last drawn state, so unrelated pilot changes do not redraw the sidebar.
    shown: Option<Shown>,
}

impl PilotIndicator {
    pub const fn new(host: WindowActions) -> Self {
        Self {
            host,
            pilot: None,
            shown: None,
        }
    }

    /// Follows the window's project runner.
    pub fn set_pilot(&mut self, pilot: Entity<PilotProject>, cx: &mut Context<'_, Self>) {
        if self
            .pilot
            .as_ref()
            .is_some_and(|(current, _)| current == &pilot)
        {
            return;
        }
        let subscription = cx.observe(&pilot, |indicator, pilot, cx| {
            let next = shown_state(pilot.read(cx));
            if indicator.shown != next {
                indicator.shown = next;
                cx.notify();
            }
        });
        self.shown = shown_state(pilot.read(cx));
        self.pilot = Some((pilot, subscription));
        cx.notify();
    }

    /// Follows the runner of the window's new project, or none when its Pilot was never opened.
    pub fn follow_project(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
        let current = self.pilot.as_ref().map(|(pilot, _)| pilot);
        match PilotHub::follow(project, current, cx) {
            Follow::Keep => {}
            Follow::Show(pilot) => self.set_pilot(pilot, cx),
            Follow::Clear => {
                self.pilot = None;
                if self.shown.take().is_some() {
                    cx.notify();
                }
            }
        }
    }
}

/// What the indicator draws (compared on every Pilot change, so it allocates nothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    mode: FleetMode,
    label: &'static str,
    /// Every run waits for a provider.
    waiting: bool,
    runs: usize,
    first: Option<u64>,
}

/// What the indicator shows: nothing while idle, else the state and the running issues.
fn shown_state(pilot: &PilotProject) -> Option<Shown> {
    let fleet = &pilot.fleet;
    fleet.is_active().then(|| Shown {
        mode: fleet.mode(),
        label: creso_i18n::library_text(fleet.label()),
        waiting: !fleet.runs().is_empty()
            && fleet
                .runs()
                .values()
                .all(|run| run.step == RunStep::Waiting),
        runs: fleet.runs().len(),
        first: fleet.runs().keys().next().copied(),
    })
}

impl Render for PilotIndicator {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PilotIndicator");
        let Some(shown) = self.shown else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (icon, color) = match shown.mode {
            FleetMode::Paused => (LucideIcon::Pause, theme.muted_foreground),
            _ if shown.waiting => (LucideIcon::TriangleAlert, theme.warning),
            _ => (LucideIcon::Play, theme.success),
        };
        let label = super::fleet_view::indicator_label(shown.label, shown.runs, shown.first);
        let host = self.host.clone();
        div()
            .id("sidebar-pilot-indicator")
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .text_xs()
            .cursor_pointer()
            .hover(|style| style.bg(theme.list_hover))
            .on_click(move |_, window, cx| {
                host.dispatch(WindowAction::OpenPilot, window, cx);
            })
            .child(Icon::new(icon).xsmall().text_color(color))
            .child(div().truncate().child(label))
            .into_any_element()
    }
}
