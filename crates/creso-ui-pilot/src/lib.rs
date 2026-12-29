//! Native UI and GPUI runners for Creso Pilot and Routines.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

pub mod activity;
pub mod automation;
pub mod away;
mod host;
pub mod pilot;
pub mod routines;

pub use host::{WindowAction, WindowActions};
