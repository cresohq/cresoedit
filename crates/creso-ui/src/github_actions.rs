//! "Actions" view of the fullscreen AI workspace: GitHub Actions workflow runs, their jobs and
//! logs, reruns, cancellation, and manual dispatch through the `gh` CLI.

mod detail;
mod dispatch;
pub(crate) mod model;
mod render;
mod view;

pub(crate) use view::ActionsView;
