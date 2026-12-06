//! "Pull requests" view of the fullscreen AI workspace: list, detail, actions, and agent reviews
//! through the `gh` CLI.

mod detail;
mod fix;
pub(crate) mod gh_status;
pub(crate) mod model;
mod render;
pub(crate) mod review;
pub(crate) mod ui;
mod view;

pub(crate) use fix::prepare_worktree as prepare_fix_worktree;
pub(crate) use view::PullRequestsView;
