//! Workspace integrations for the pull request and GitHub Actions views.
mod host;

pub(crate) use creso_ui_git::pull_requests::PullRequestsView;
pub(crate) use host::WorkspaceGitHubHost;
