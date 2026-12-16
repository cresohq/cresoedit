//! Workspace wiring for the Git sidebar and the center-pane diff viewer.

mod diff_view;
mod model_bridge;
mod sidebar_bridge;

pub(crate) use creso_ui_git::git_panel::*;
pub(crate) use model_bridge::git_panel_model;
pub(crate) use sidebar_bridge::sidebar_host;
