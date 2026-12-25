//! Native UI and GPUI runners for Creso Pilot and Routines.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

pub mod activity;
pub mod automation;
mod host;
pub mod pilot;
pub mod routines;

pub use host::{WindowAction, WindowActions};
