//! Creso Pilot in the UI: one runner entity per project ([`PilotProject`]), the Pilot view of
//! the fullscreen AI workspace, and the sidebar indicator.

mod actions;
mod archive;
mod availability;
mod chat_start;
mod choices;
mod follow;
mod indicator;
mod label_choices;
mod label_picker;
mod manual_test_text;
mod models;
mod ops;
pub(crate) mod project;
pub(crate) mod remote;
mod restore;
mod retry;
pub(crate) mod save_queue;
mod settings_render;
pub(crate) mod thinking_menu;
mod view;
mod view_archive;
mod view_manual_tests;
mod view_sections;
mod view_settings;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::{App, AppContext as _, BorrowAppContext, Entity, Global};

pub(crate) use choices::ModelChoice;
pub(crate) use follow::Follow;
pub(crate) use indicator::PilotIndicator;
pub(crate) use models::ModelCatalog;
pub(crate) use project::PilotProject;
pub(crate) use restore::chat_cwd_restore;
pub(crate) use settings_render::{account_label, docs_button};
pub(crate) use view::PilotView;
pub(crate) use view_settings::block_reason;

/// Pilot runners by project. Only contains projects whose Pilot view was opened.
#[derive(Default)]
pub(crate) struct PilotHub {
    projects: HashMap<PathBuf, Entity<PilotProject>>,
}

impl Global for PilotHub {}

impl PilotHub {
    /// The project's runner, created on first use.
    pub(crate) fn project(project: &Path, cx: &mut App) -> Entity<PilotProject> {
        if let Some(existing) = Self::get(project, cx) {
            return existing;
        }
        let entity = cx.new(|_| PilotProject::new(project.to_path_buf()));
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.update_global::<Self, _>(|hub, _| {
            hub.projects.insert(project.to_path_buf(), entity.clone());
        });
        entity
    }

    /// The project's runner if it exists.
    pub(crate) fn get(project: &Path, cx: &App) -> Option<Entity<PilotProject>> {
        cx.try_global::<Self>()?.projects.get(project).cloned()
    }

    /// What a window view following `current` does now that the window shows `project`
    /// (see [`follow::follow_runner`]). Never creates a runner.
    pub(crate) fn follow(
        project: &Path,
        current: Option<&Entity<PilotProject>>,
        cx: &App,
    ) -> Follow<Entity<PilotProject>> {
        cx.try_global::<Self>().map_or_else(
            || follow::follow_runner(&HashMap::new(), project, current),
            |hub| follow::follow_runner(&hub.projects, project, current),
        )
    }
}
