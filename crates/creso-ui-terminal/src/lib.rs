//! Native terminal panel for CresoEdit.

#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

mod terminal_panel;

pub use terminal_panel::{
    FollowedTask, TaskRun, TerminalHost, TerminalLayoutProps, TerminalView, TerminalViewEvent,
};
