//! "Pull requests" view of the fullscreen AI workspace: list, detail, actions, and agent reviews
//! through the `gh` CLI.

mod detail;
mod fix;
mod host;
pub mod model;
mod render;
mod review;
mod view;

pub use fix::prepare_worktree as prepare_fix_worktree;
pub use view::PullRequestsView;

pub use host::{
    PullRequestChat, PullRequestHost, PullRequestPatch, ReviewTurnCallback, ReviewTurnEnd,
    StartedChat,
};
