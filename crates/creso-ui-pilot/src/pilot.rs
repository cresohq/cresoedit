//! Creso Pilot in the UI: one runner entity per project ([`PilotProject`]), the Pilot view of
//! the fullscreen AI workspace, and the sidebar indicator.

mod actions;
mod agent_run;
mod archive;
mod availability;
mod chat_start;
mod choices;
pub(crate) mod confirm;
pub(crate) mod entry_menus;
mod finish_run;
mod fleet_view;
mod follow;
mod indicator;
mod kept_work;
mod label_choices;
mod label_picker;
mod left_behind;
mod limit_reset;
mod manual_test_text;
mod ops;
mod prepare;
pub(crate) mod project;
pub mod remote;
mod restore;
mod retry;
mod retry_timer;
pub(crate) mod save_queue;
mod settings_draft;
mod settings_editor;
mod settings_pages;
mod settings_providers;
mod settings_render;
mod settings_templates;
mod template_load;
pub(crate) mod thinking_menu;
mod user_templates;
mod view;
mod view_archive;
mod view_left_behind;
mod view_manual_tests;
mod view_runs;
mod view_sections;

#[cfg(all(test, unix))]
pub(crate) use prepare::tests::fake_gh;
#[cfg(test)]
pub(crate) use prepare::tests::git as test_git;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_kit::{App, AppContext as _, BorrowAppContext, Entity, Global};
use creso_pilot::FleetEvent;

pub use creso_ui_agents::live_menu::{known_catalog_menu, live_catalog_menu};
pub use creso_ui_agents::model_catalog::{ModelCatalog, ModelChoice};
pub use follow::Follow;
pub use indicator::PilotIndicator;
pub use project::PilotProject;
pub use restore::{PreparePullRequestWorktree, chat_cwd_restore};
pub use settings_editor::PilotSettingsEditor;
pub(crate) use settings_editor::block_reason;
pub use settings_pages::PilotSettingsPage;
pub use view::PilotView;

/// Pilot runners by project. Only contains projects whose Pilot view or settings were opened
/// (or that a Companion follows).
#[derive(Debug, Default)]
pub struct PilotHub {
    projects: HashMap<PathBuf, Entity<PilotProject>>,
}

impl Global for PilotHub {}

/// Set while the Creso Pilot setting is off. The hub itself stays: Routines read the providers
/// and the full-auto confirmation from a project's Pilot settings.
struct PilotOff;

impl Global for PilotOff {}

impl PilotHub {
    /// `true` while the Creso Pilot setting is on.
    pub fn enabled(cx: &App) -> bool {
        !cx.has_global::<PilotOff>()
    }

    /// Applies the Creso Pilot setting (at startup and whenever it changes). Turning it off
    /// stops every project's Pilot like its Stop button; nothing starts one until it is on.
    pub fn apply_setting(enabled: bool, cx: &mut App) {
        match (enabled, Self::enabled(cx)) {
            (true, false) => {
                cx.remove_global::<PilotOff>();
            }
            (false, true) => {
                cx.set_global(PilotOff);
                for pilot in Self::all(cx) {
                    pilot.update(cx, |pilot, cx| {
                        if !pilot.is_idle() {
                            pilot.dispatch(FleetEvent::Stop, cx);
                        }
                    });
                }
            }
            _ => {}
        }
    }

    /// How many issues the project's Pilot works on right now.
    pub fn running_issues(project: &Path, cx: &App) -> usize {
        Self::get(project, cx).map_or(0, |pilot| pilot.read(cx).fleet.runs().len())
    }

    /// The project's runner, created on first use.
    pub fn project(project: &Path, cx: &mut App) -> Entity<PilotProject> {
        if let Some(existing) = Self::get(project, cx) {
            return existing;
        }
        let entity = cx.new(|_| PilotProject::new(project.to_path_buf()));
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
            creso_ui_agents::editor::on_account_limit_reset(
                limit_reset::on_account_limit_reset,
                cx,
            );
        }
        cx.update_global::<Self, _>(|hub, _| {
            hub.projects.insert(project.to_path_buf(), entity.clone());
        });
        entity
    }

    /// Every project's runner.
    pub(crate) fn all(cx: &App) -> Vec<Entity<PilotProject>> {
        cx.try_global::<Self>()
            .map_or_default(|hub| hub.projects.values().cloned().collect())
    }

    /// Every project's runner, without copying the list.
    pub(crate) fn projects(cx: &App) -> impl Iterator<Item = &Entity<PilotProject>> {
        cx.try_global::<Self>()
            .into_iter()
            .flat_map(|hub| hub.projects.values())
    }

    /// The projects that have a runner.
    pub(crate) fn loaded_paths(cx: &App) -> impl Iterator<Item = &PathBuf> {
        cx.try_global::<Self>()
            .into_iter()
            .flat_map(|hub| hub.projects.keys())
    }

    /// The project's runner if it exists.
    pub fn get(project: &Path, cx: &App) -> Option<Entity<PilotProject>> {
        cx.try_global::<Self>()?.projects.get(project).cloned()
    }

    /// Forgets the project's runner, because its folder is about to be renamed. Only after
    /// [`crate::activity::can_unload`] said so.
    pub(crate) fn forget(project: &Path, cx: &mut App) {
        if Self::get(project, cx).is_some() {
            cx.update_global::<Self, _>(|hub, _| {
                hub.projects.remove(project);
            });
        }
    }

    /// Finds which existing runner a window view should follow after switching projects.
    pub fn follow(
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
