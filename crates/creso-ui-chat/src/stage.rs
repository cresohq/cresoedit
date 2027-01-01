//! What the agent view shows beside the rail: the active chat, the pull request
//! view, GitHub Actions, Creso Pilot, or Routines, each only while it is turned on. The feature
//! views are their own entities, created on first open.

mod away;

use std::path::Path;

use creso_core::ai_workspace::AiWorkspaceSettings;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement, IntoElement,
    ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::config::RoutinesEntry;
use super::{AgentPanelView, Chat, ChatContext};
use away::AwayViews;
use creso_ui_git::github_actions::ActionsView;
use creso_ui_git::pull_requests::PullRequestsView;
use creso_ui_pilot::pilot::{Follow, PilotHub, PilotView};
use creso_ui_pilot::routines::{RoutinesHub, RoutinesView};

/// Content of the fullscreen stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AiStage {
    /// The active agent chat.
    #[default]
    Chat,
    /// GitHub pull requests.
    PullRequests,
    /// GitHub Actions workflow runs.
    Actions,
    /// Creso Pilot.
    Pilot,
    /// Routines (prompts run on a schedule).
    Routines,
}

impl AiStage {
    /// The areas of the chat sidebar, in their order.
    const AREAS: [Self; 4] = [
        Self::PullRequests,
        Self::Actions,
        Self::Pilot,
        Self::Routines,
    ];

    /// Whether a project of another computer has the area. GitHub is used with the folder and the
    /// `gh` of this computer, so it is not one of them.
    const fn is_away(self) -> bool {
        matches!(self, Self::Chat | Self::Pilot | Self::Routines)
    }

    /// Whether the area is turned on; an area that is on is shown, one that is off is not.
    const fn is_on(self, areas: AiWorkspaceSettings, routines: RoutinesEntry) -> bool {
        match self {
            Self::Chat => true,
            Self::PullRequests => areas.pull_requests,
            Self::Actions => areas.actions,
            Self::Pilot => areas.pilot,
            Self::Routines => routines.is_shown(),
        }
    }

    const fn row_id(self) -> &'static str {
        match self {
            Self::Chat => "ai-stage-chat",
            Self::PullRequests => "ai-stage-prs",
            Self::Actions => "ai-stage-actions",
            Self::Pilot => "ai-stage-pilot",
            Self::Routines => "ai-stage-routines",
        }
    }

    const fn icon(self) -> LucideIcon {
        match self {
            Self::Chat => LucideIcon::Bot,
            Self::PullRequests => LucideIcon::GitPullRequest,
            Self::Actions => LucideIcon::Workflow,
            Self::Pilot => LucideIcon::Play,
            Self::Routines => LucideIcon::CalendarClock,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Chat => tr!("agents.fullscreen_rail.chats"),
            Self::PullRequests => tr!("agents.stage.pull_requests"),
            Self::Actions => tr!("agents.stage.actions"),
            Self::Pilot => "Creso Pilot",
            Self::Routines => tr!("agents.stage.routines"),
        }
    }
}

/// Lazily created feature views of the fullscreen stage.
#[derive(Default)]
pub(crate) struct StageViews {
    pub(crate) stage: AiStage,
    pull_requests: Option<Entity<PullRequestsView>>,
    actions: Option<Entity<ActionsView>>,
    pilot: Option<Entity<PilotView>>,
    routines: Option<Entity<RoutinesView>>,
    away: AwayViews,
}

impl StageViews {
    /// Drops the views of areas that were turned off; when one of them is shown, the chat comes
    /// back. Routines has its own setting and falls back while rendering.
    pub(super) fn close_areas_turned_off(&mut self, areas: AiWorkspaceSettings) {
        if !areas.pull_requests {
            self.pull_requests = None;
        }
        if !areas.actions {
            self.actions = None;
        }
        if !areas.pilot {
            self.pilot = None;
            self.away.pilot = None;
        }
        if !self.stage.is_on(areas, RoutinesEntry::Shown) {
            self.stage = AiStage::Chat;
        }
    }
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
            let host = self.services.github.clone();
            let view = cx.new(|cx| PullRequestsView::new(project, host, window, cx));
            self.stage_views.pull_requests = Some(view.clone());
            view
        };
        view.update(cx, PullRequestsView::refresh);
        self.stage_views.stage = AiStage::PullRequests;
        cx.notify();
    }

    fn open_actions(&mut self, cx: &mut Context<'_, Self>) {
        let Some(project) = self.state.attached_cwd.clone() else {
            return;
        };
        let view = if let Some(view) = &self.stage_views.actions {
            view.update(cx, |view, cx| view.set_project(&project, cx));
            view.clone()
        } else {
            let host = self.services.github.clone();
            let view = cx.new(|cx| ActionsView::new(project, host, cx));
            self.stage_views.actions = Some(view.clone());
            view
        };
        self.stage_views.stage = AiStage::Actions;
        view.update(cx, ActionsView::opened);
        cx.notify();
    }

    /// Resume live Actions updates or load PRs after a project switch while hidden.
    pub(crate) fn resume_github_stage(&mut self, cx: &mut Context<'_, Self>) {
        if self.stage_views.stage == AiStage::PullRequests
            && let Some(view) = &self.stage_views.pull_requests
            && view.read(cx).needs_refresh()
        {
            view.update(cx, PullRequestsView::refresh);
        }
        if self.shows_actions()
            && let Some(view) = &self.stage_views.actions
        {
            view.update(cx, ActionsView::opened);
        }
    }

    /// Whether the stage shows GitHub Actions (its live refresh stops otherwise).
    pub fn shows_actions(&self) -> bool {
        self.stage_views.stage == AiStage::Actions
    }

    /// Invalidate both GitHub views on project switch. Only reload the visible one.
    pub fn follow_project_github(
        &self,
        project: &Path,
        stage_on_screen: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(view) = &self.stage_views.pull_requests
            && view.read(cx).project() != project
        {
            view.update(cx, |view, cx| view.set_project(project, cx));
            if stage_on_screen && self.stage_views.stage == AiStage::PullRequests {
                view.update(cx, PullRequestsView::refresh);
            }
        }
        let Some(view) = self.stage_views.actions.clone() else {
            return;
        };
        if view.read(cx).project() == project {
            return;
        }
        view.update(cx, |view, cx| view.set_project(project, cx));
        if stage_on_screen && self.shows_actions() {
            view.update(cx, ActionsView::opened);
        }
    }

    /// Whether the stage shows Creso Pilot (in the agent view).
    pub fn shows_pilot(&self) -> bool {
        self.stage_views.stage == AiStage::Pilot
    }

    /// Shows Creso Pilot for the attached project (only while it is turned on).
    pub(crate) fn open_pilot(&mut self, cx: &mut Context<'_, Self>) {
        if !self.state.config.areas.pilot {
            return;
        }
        let Some(project) = self.state.attached_cwd.clone() else {
            return;
        };
        if self.state.is_away() {
            self.open_away_pilot(project, cx);
            return;
        }
        let pilot = PilotHub::project(&project, cx);
        let reuse = self
            .stage_views
            .pilot
            .as_ref()
            .filter(|view| view.read(cx).pilot() == &pilot)
            .cloned();
        let view = reuse.unwrap_or_else(|| {
            let markdown = super::selectable_markdown::markdown_actions(&self.workspace);
            let host = self.services.window_actions.clone();
            let view = cx.new(|cx| PilotView::new(pilot.clone(), host, markdown, cx));
            self.stage_views.pilot = Some(view.clone());
            view
        });
        view.update(cx, PilotView::opened);
        // Deferred: this may run inside a workspace update (sidebar indicator, settings modal).
        let workspace = self.workspace.clone();
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |ws, cx| {
                ws.attach_pilot_indicator(pilot, cx);
            });
        });
        self.stage_views.stage = AiStage::Pilot;
        cx.notify();
    }

    /// Shows Routines for the attached project (only while the setting is on).
    pub(crate) fn open_routines(&mut self, cx: &mut Context<'_, Self>) {
        let Some(project) = self.state.attached_cwd.clone() else {
            return;
        };
        if self.state.is_away() {
            self.open_away_routines(project, cx);
            return;
        }
        let Some(runner) = RoutinesHub::project(&project, cx) else {
            return;
        };
        let reuse = self
            .stage_views
            .routines
            .as_ref()
            .filter(|view| view.read(cx).project() == &runner)
            .cloned();
        let view = reuse.unwrap_or_else(|| {
            let host = self.services.window_actions.clone();
            let view = cx.new(|cx| RoutinesView::new(runner, host, cx));
            self.stage_views.routines = Some(view.clone());
            view
        });
        let twelve_hour = super::twelve_hour(cx);
        view.update(cx, |view, cx| view.opened(twelve_hour, cx));
        self.stage_views.stage = AiStage::Routines;
        cx.notify();
    }

    /// Drops a Routines view of another project after the window switched to `project`; a
    /// shown Routines stage then shows the new project's routines.
    pub fn follow_project_routines(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
        let Some(view) = &self.stage_views.routines else {
            return;
        };
        let current = view.read(cx).project().read(cx).path();
        if current == creso_core::canonicalize_project_path(project) {
            return;
        }
        self.stage_views.routines = None;
        if self.stage_views.stage == AiStage::Routines {
            self.stage_views.stage = AiStage::Chat;
            self.open_routines(cx);
        }
    }

    /// Drops a Pilot view of another project after the window switched to `project`. While the
    /// fullscreen stage shows Pilot, it shows the new project's Pilot; a hidden Pilot stage falls
    /// back to the chat so it never opens on another project's runner.
    pub fn follow_project_pilot(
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

    /// Goes back to the chat when the window leaves or reaches another computer: the areas are
    /// still those of the project before.
    pub(super) fn leave_areas(&mut self, cx: &mut Context<'_, Self>) {
        self.stage_views.away = AwayViews::default();
        self.show_chat_stage(cx);
    }

    /// The feature view to draw instead of the chat, if one is selected.
    pub(super) fn render_feature_stage(&self) -> Option<AnyElement> {
        fn filled(view: impl IntoElement) -> AnyElement {
            div()
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .child(view)
                .into_any_element()
        }
        let views = &self.stage_views;
        match views.stage {
            AiStage::Chat => None,
            AiStage::PullRequests => views.pull_requests.clone().map(filled),
            AiStage::Actions => views.actions.clone().map(filled),
            AiStage::Pilot => {
                let away = views.away.pilot.clone().map(filled);
                away.or_else(|| views.pilot.clone().map(filled))
            }
            // Turned off in Settings while shown: back to the chat.
            AiStage::Routines if !self.state.config.routines.is_shown() => None,
            AiStage::Routines => {
                let away = views.away.routines.clone().map(filled);
                away.or_else(|| views.routines.clone().map(filled))
            }
        }
    }

    /// The areas above the chat list, one row each; `None` when all of them are turned off.
    pub(super) fn render_stage_switcher(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let shown = AiStage::AREAS
            .into_iter()
            .filter(|stage| stage.is_on(self.state.config.areas, self.state.config.routines))
            .filter(|stage| stage.is_away() || !self.state.is_away())
            .map(|stage| self.render_stage_row(stage, cx))
            .collect::<Vec<_>>();
        (!shown.is_empty()).then(|| div().flex().flex_col().gap_0p5().children(shown))
    }

    /// An area's row: icon, name, and how many runs work in it right now.
    fn render_stage_row(&self, stage: AiStage, cx: &Context<'_, Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let active = self.stage_views.stage == stage;
        let hover = theme.secondary_hover;
        let running = self
            .state
            .attached_cwd
            .as_deref()
            .map_or(0, |project| match stage {
                AiStage::Pilot | AiStage::Routines if self.state.is_away() => {
                    away::running(stage, project, cx)
                }
                AiStage::Pilot => PilotHub::running_issues(project, cx),
                AiStage::Routines => creso_ui_pilot::activity::running_routines(project, cx),
                AiStage::Chat | AiStage::PullRequests | AiStage::Actions => 0,
            });
        div()
            .id(stage.row_id())
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .text_xs()
            .text_color(theme.foreground)
            .cursor_pointer()
            .when(active, |row| row.bg(theme.primary.opacity(0.28)))
            .when(!active, |row| row.hover(move |style| style.bg(hover)))
            .on_click(cx.listener(move |panel, _, window, cx| match stage {
                AiStage::Chat => panel.show_chat_stage(cx),
                AiStage::PullRequests => panel.open_pull_requests(window, cx),
                AiStage::Actions => panel.open_actions(cx),
                AiStage::Pilot => panel.open_pilot(cx),
                AiStage::Routines => panel.open_routines(cx),
            }))
            .child(
                Icon::new(stage.icon())
                    .xsmall()
                    .text_color(theme.muted_foreground),
            )
            .child(div().flex_1().min_w_0().truncate().child(stage.label()))
            .when(running > 0, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_color(theme.success)
                        .child(running.to_string()),
                )
            })
    }
}

#[cfg(feature = "test-support")]
impl AgentPanelView {
    /// The Creso Pilot runner the stage shows (render scenarios in `perf_harness`).
    pub fn pilot_for_perf(
        &self,
        cx: &creso_kit::App,
    ) -> Option<Entity<creso_ui_pilot::pilot::PilotProject>> {
        self.stage_views
            .pilot
            .as_ref()
            .map(|view| view.read(cx).pilot().clone())
    }
}

/// The agent view's areas, opened from the rest of the window.
impl Chat {
    /// Opens the agent view and one of its views in it with `show`.
    fn show_stage(
        &mut self,
        show: fn(&mut AgentPanelView, &mut Context<'_, AgentPanelView>),
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        if !self.is_chat_fullscreen() {
            self.toggle_agent_fullscreen(window, cx);
        }
        self.panel().update(cx, show);
    }

    /// Opens the agent view on Creso Pilot (sidebar indicator click), or says where
    /// to turn it on.
    pub fn open_pilot_view(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        if !self.config().ai_workspace.pilot {
            self.set_info(tr!("pilot.project.turned_off"));
            cx.notify();
            return;
        }
        self.show_stage(AgentPanelView::open_pilot, window, cx);
    }

    /// Opens the agent view on Routines (only while Routines is on).
    pub fn open_routines_view(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.show_stage(AgentPanelView::open_routines, window, cx);
    }

    /// The Open Creso Pilot shortcut: opens Creso Pilot like `open_pilot_view`, or closes
    /// the agent view when it already shows Pilot (like ⌘I).
    pub fn toggle_pilot_view(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        if self.is_chat_fullscreen() && self.panel().read(cx).shows_pilot() {
            if self.is_away(cx) {
                // The chat is behind it, not an editor.
                self.panel().update(cx, |panel, cx| {
                    panel.show_chat_stage(cx);
                    cx.notify();
                });
            } else {
                self.toggle_agent_fullscreen(window, cx);
            }
        } else {
            self.open_pilot_view(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AiStage, AiWorkspaceSettings, RoutinesEntry, StageViews};

    #[test]
    fn an_area_shows_exactly_while_it_is_on() {
        let shown = |areas, routines| {
            AiStage::AREAS
                .into_iter()
                .filter(|stage| stage.is_on(areas, routines))
                .collect::<Vec<_>>()
        };
        let mut areas = AiWorkspaceSettings::default();
        assert_eq!(shown(areas, RoutinesEntry::Shown), AiStage::AREAS);
        areas.pilot = false;
        areas.pull_requests = false;
        assert_eq!(
            shown(areas, RoutinesEntry::Shown),
            [AiStage::Actions, AiStage::Routines]
        );
        areas.actions = false;
        assert_eq!(shown(areas, RoutinesEntry::Hidden), []);
    }

    #[test]
    fn turning_off_the_shown_area_returns_to_the_chat() {
        let mut views = StageViews {
            stage: AiStage::Pilot,
            ..StageViews::default()
        };
        let mut areas = AiWorkspaceSettings {
            actions: false,
            ..AiWorkspaceSettings::default()
        };
        views.close_areas_turned_off(areas);
        assert_eq!(views.stage, AiStage::Pilot, "another area was turned off");
        areas.pilot = false;
        views.close_areas_turned_off(areas);
        assert_eq!(views.stage, AiStage::Chat);
    }
}
