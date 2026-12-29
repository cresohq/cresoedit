//! Environment Manager: named sets of environment variables per project.
//!
//! The definitions are read once when a project opens (one small file, in the background) and
//! resolved only when a terminal, task or opted-in agent starts. Nothing polls or scans; with no
//! environments defined, the status bar shows nothing and launches are unchanged. See
//! [`creso_projects::environments`] for precedence and storage.

mod bridge;
mod choices;
mod editor;
mod editor_view;
mod registry;

pub(crate) use bridge::{
    active_root, choose, load_project_environments, on_choose_environment, open_environment_menu,
    open_settings_page,
};
pub(crate) use choices::{EnvironmentChoice, quick_open_entries};
pub(crate) use editor::EnvironmentEditor;
pub(crate) use editor_view::env_color;
pub(crate) use registry::{
    EnvironmentRegistry, agent_launch_env, can_unload, for_agents, forget, launch_env,
    loaded_projects, project,
};
#[cfg(test)]
pub(crate) use {bridge::ChooseEnvironment, registry::modify};
