//! What the fullscreen AI workspace shows beside the rail: the active chat, the pull request
//! view, or Creso Pilot. The two feature views are their own entities, created on first open.

use std::path::Path;

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement, IntoElement,
    ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::AgentPanelView;
use crate::pilot::{Follow, PilotHub, PilotView};
use crate::pull_requests::PullRequestsView;

/// Content of the fullscreen stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AiStage {
    /// The active agent chat.
    #[default]
    Chat,
    /// GitHub pull requests.
    PullRequests,
    /// Creso Pilot.
    Pilot,
}

/// Lazily created feature views of the fullscreen stage.
#[derive(Default)]
pub(crate) struct StageViews {
    pub(crate) stage: AiStage,
    pull_requests: Option<Entity<PullRequestsView>>,
    pilot: Option<Entity<PilotView>>,
}

impl AgentPanelView {
    /// Shows the chat again (after picking a chat in the rail).
    pub(crate) fn show_chat_stage(&mut self, cx: &mut Context<'_, Self>) {
        if self.stage_views.stage != AiStage::Chat {
            self.stage_views.stage = AiStage::Chat;
            cx.notify();
        }
    }

    fn open_pull_requests(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(project) = self.state.attached_cwd.clone() else {
            return;
        };
        let view = if let Some(view) = &self.stage_views.pull_requests {
            view.update(cx, |view, cx| view.set_project(&project, cx));
            view.clone()
        } else {
            let workspace = self.workspace.clone();
            let view = cx.new(|cx| PullRequestsView::new(project, workspace, window, cx));
            self.stage_views.pull_requests = Some(view.clone());
            view
        };
        view.update(cx, PullRequestsView::refresh);
        self.stage_views.stage = AiStage::PullRequests;
        cx.notify();
    }

    /// Whether the stage shows Creso Pilot (in the fullscreen AI workspace).
    pub(crate) fn shows_pilot(&self) -> bool {
        self.stage_views.stage == AiStage::Pilot
    }

    /// Shows Creso Pilot for the attached project.
    pub(crate) fn open_pilot(&mut self, cx: &mut Context<'_, Self>) {
        let Some(project) = self.state.attached_cwd.clone() else {
            return;
        };
        let pilot = PilotHub::project(&project, cx);
        let reuse = self
            .stage_views
            .pilot
            .as_ref()
            .filter(|view| view.read(cx).pilot() == &pilot)
            .cloned();
        let view = reuse.unwrap_or_else(|| {
            let workspace = self.workspace.clone();
            let view = cx.new(|cx| PilotView::new(pilot.clone(), workspace, cx));
            self.stage_views.pilot = Some(view.clone());
            view
        });
        view.update(cx, PilotView::opened);
        // Deferred: this may run inside a workspace update (sidebar indicator, settings modal).
        let workspace = self.workspace.clone();
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |ws, cx| {
                crate::workspace::pull_requests::attach_pilot_indicator(ws, pilot, cx);
            });
        });
        self.stage_views.stage = AiStage::Pilot;
        cx.notify();
    }

    /// Drops a Pilot view of another project after the window switched to `project`. While the
    /// fullscreen stage shows Pilot, it shows the new project's Pilot; a hidden Pilot stage falls
    /// back to the chat so it never opens on another project's runner.
    pub(crate) fn follow_project_pilot(
        &mut self,
        project: &Path,
        stage_on_screen: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(view) = &self.stage_views.pilot else {
            return;
        };
        let current = view.read(cx).pilot().clone();
        if PilotHub::follow(project, Some(&current), cx) == Follow::Keep {
            return;
        }
        self.stage_views.pilot = None;
        if self.stage_views.stage != AiStage::Pilot {
            return;
        }
        if stage_on_screen {
            self.open_pilot(cx);
        } else {
            self.stage_views.stage = AiStage::Chat;
            cx.notify();
        }
    }

    /// The feature view to draw instead of the chat, if one is selected.
    pub(super) fn render_feature_stage(&self) -> Option<AnyElement> {
        match self.stage_views.stage {
            AiStage::Chat => None,
            AiStage::PullRequests => self.stage_views.pull_requests.clone().map(|view| {
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .child(view)
                    .into_any_element()
            }),
            AiStage::Pilot => self.stage_views.pilot.clone().map(|view| {
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .child(view)
                    .into_any_element()
            }),
        }
    }

    /// Rail entries above the chat list: two tiles side by side.
    pub(super) fn render_stage_switcher(&self, cx: &Context<'_, Self>) -> Div {
        let stage = self.stage_views.stage;
        div()
            .flex()
            .flex_row()
            .gap_1p5()
            .pt_1()
            .child(
                stage_tile(
                    "ai-stage-prs",
                    LucideIcon::Inbox,
                    "Pull requests",
                    stage == AiStage::PullRequests,
                    cx,
                )
                .on_click(cx.listener(|panel, _, window, cx| {
                    panel.open_pull_requests(window, cx);
                })),
            )
            .child(
                stage_tile(
                    "ai-stage-pilot",
                    LucideIcon::Play,
                    "Creso Pilot",
                    stage == AiStage::Pilot,
                    cx,
                )
                .on_click(cx.listener(|panel, _, _, cx| panel.open_pilot(cx))),
            )
    }
}

/// A rail tile: icon above its label, highlighted while its view is shown.
fn stage_tile(
    id: &'static str,
    icon: LucideIcon,
    label: &'static str,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (bg, border) = if active {
        (theme.secondary_hover, theme.primary)
    } else {
        (theme.secondary, theme.border)
    };
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_1p5()
        .pt_2p5()
        .pb_2()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(theme.foreground)
        .text_xs()
        .cursor_pointer()
        .hover(|style| style.bg(theme.secondary_hover))
        .child(Icon::new(icon).small())
        .child(label)
}

#[cfg(test)]
impl AgentPanelView {
    /// The Creso Pilot runner the stage shows (render scenarios in `perf_harness`).
    pub(crate) fn pilot_for_perf(
        &self,
        cx: &gpui_kit::App,
    ) -> Option<Entity<crate::pilot::PilotProject>> {
        self.stage_views
            .pilot
            .as_ref()
            .map(|view| view.read(cx).pilot().clone())
    }
}
