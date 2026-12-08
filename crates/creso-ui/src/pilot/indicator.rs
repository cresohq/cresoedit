//! Small sidebar indicator shown while the Pilot runs or is paused. Reads only its own pilot
//! entity (never the workspace) and draws nothing while the Pilot is idle.

use std::path::Path;

use creso_pilot::PilotState;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div,
};

use super::{Follow, PilotHub, PilotProject};
use crate::workspace::CresoWorkspace;

pub(crate) struct PilotIndicator {
    workspace: WeakEntity<CresoWorkspace>,
    pilot: Option<(Entity<PilotProject>, Subscription)>,
    /// Last drawn state, so unrelated pilot changes do not redraw the sidebar.
    shown: Option<(PilotState, Option<u64>)>,
}

impl PilotIndicator {
    pub(crate) const fn new(workspace: WeakEntity<CresoWorkspace>) -> Self {
        Self {
            workspace,
            pilot: None,
            shown: None,
        }
    }

    /// Follows the window's project runner.
    pub(crate) fn set_pilot(&mut self, pilot: Entity<PilotProject>, cx: &mut Context<'_, Self>) {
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
    pub(crate) fn follow_project(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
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

/// What the indicator shows: nothing while idle, else the state and the current issue.
fn shown_state(pilot: &PilotProject) -> Option<(PilotState, Option<u64>)> {
    pilot.state.is_active().then(|| {
        (
            pilot.state,
            pilot.current.as_ref().map(|run| run.issue.number),
        )
    })
}

impl Render for PilotIndicator {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PilotIndicator");
        let Some((state, issue)) = self.shown else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (icon, color) = match state {
            PilotState::Paused => (LucideIcon::Pause, theme.muted_foreground),
            PilotState::Waiting { .. } => (LucideIcon::TriangleAlert, theme.warning),
            _ => (LucideIcon::Play, theme.success),
        };
        let label = issue.map_or_else(
            || format!("Creso Pilot · {}", state.label()),
            |number| format!("Creso Pilot · #{number} · {}", state.label()),
        );
        let workspace = self.workspace.clone();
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
                let _ = workspace.update(cx, |ws, cx| {
                    crate::workspace::pull_requests::open_pilot_view(ws, window, cx);
                });
            })
            .child(Icon::new(icon).xsmall().text_color(color))
            .child(div().truncate().child(label))
            .into_any_element()
    }
}
