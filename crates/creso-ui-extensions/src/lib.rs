//! Native panels, dialogs, and progress indicators for extensions.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

pub mod extension_dialogs;
pub mod extension_panel;
