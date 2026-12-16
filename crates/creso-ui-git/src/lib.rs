//! Native Git, pull request, and GitHub Actions views.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

pub mod git_panel;
pub mod github_actions;
pub mod pull_requests;
