//! Agent session state, persistence, and UI integration for CresoEdit.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

pub mod account_usage;
pub mod agent_panel;
pub mod agent_registry;
pub mod host;
pub mod model_catalog;
pub mod reset_credits;
#[cfg(test)]
mod scenarios;
