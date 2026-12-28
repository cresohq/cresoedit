//! Native Git, pull request, and GitHub Actions views.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

mod gh_setup;
pub mod git_panel;
pub mod github_actions;
pub mod pull_requests;
