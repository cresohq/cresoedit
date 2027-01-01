//! "Actions" view of the agent view: GitHub Actions workflow runs, their jobs and
//! logs, reruns, cancellation, and manual dispatch through the `gh` CLI.

mod detail;
mod dispatch;
mod host;
mod model;
mod render;
mod view;

pub use view::ActionsView;

pub use host::GitHubHost;
