//! The areas of a project on another computer: Creso Pilot and Routines, which run there.

use std::path::{Path, PathBuf};

use creso_kit::{App, AppContext as _, Context, Entity};
use creso_pilot::routine::RunResult;
use creso_ui_agents::away::computer_of;
use creso_ui_pilot::away::AwayPilotView;
use creso_ui_pilot::routines::AwayRoutinesView;

use super::{AgentPanelView, AiStage};

/// Their views, created on first open. A window never changes to another project of another
/// computer, and never from or to one of this computer.
#[derive(Default)]
pub(super) struct AwayViews {
    pub(super) pilot: Option<Entity<AwayPilotView>>,
    pub(super) routines: Option<Entity<AwayRoutinesView>>,
}

/// How many runs work in `stage` right now.
pub(super) fn running(stage: AiStage, project: &Path, cx: &App) -> usize {
    let about = computer_of(project, cx).and_then(|computer| computer.about.as_deref());
    let projects = about.map_or(&[][..], |about| &about.projects);
    let Some(there) = projects.iter().find(|there| there.path == project) else {
        return 0;
    };
    match stage {
        AiStage::Pilot => there.pilot.as_ref().map_or(0, |pilot| pilot.runs.len()),
        AiStage::Routines => {
            let last = there.routines.iter().flat_map(|routines| routines.iter());
            last.filter_map(|routine| routine.last_run.as_ref())
                .filter(|run| run.result == RunResult::Running)
                .count()
        }
        AiStage::Chat | AiStage::PullRequests | AiStage::Actions => 0,
    }
}

impl AgentPanelView {
    pub(super) fn open_away_pilot(&mut self, project: PathBuf, cx: &mut Context<'_, Self>) {
        let known = self.stage_views.away.pilot.clone();
        let view = known.filter(|view| view.read(cx).project() == project);
        let view = view.unwrap_or_else(|| {
            let markdown = crate::selectable_markdown::markdown_actions(&self.workspace);
            let host = self.services.window_actions.clone();
            cx.new(|cx| AwayPilotView::new(project, host, markdown, cx))
        });
        let twelve_hour = crate::twelve_hour(cx);
        view.update(cx, |view, cx| view.opened(twelve_hour, cx));
        self.stage_views.away.pilot = Some(view);
        self.stage_views.stage = AiStage::Pilot;
        cx.notify();
    }

    pub(super) fn open_away_routines(&mut self, project: PathBuf, cx: &mut Context<'_, Self>) {
        let known = self.stage_views.away.routines.clone();
        let view = known.filter(|view| view.read(cx).project() == project);
        let view = view.unwrap_or_else(|| {
            let host = self.services.window_actions.clone();
            cx.new(|cx| AwayRoutinesView::new(project, host, cx))
        });
        let twelve_hour = crate::twelve_hour(cx);
        view.update(cx, |view, cx| view.opened(twelve_hour, cx));
        self.stage_views.away.routines = Some(view);
        self.stage_views.stage = AiStage::Routines;
        cx.notify();
    }
}
