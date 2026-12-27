//! Native terminal panel for CresoEdit.

#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

mod terminal_panel;

pub use terminal_panel::{
    FollowedTask, TaskRun, TerminalHost, TerminalLayoutProps, TerminalView, TerminalViewEvent,
};
