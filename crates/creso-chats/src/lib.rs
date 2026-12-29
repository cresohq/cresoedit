//! Agents and chats without a user interface: starting and stopping agents, their turns, queues,
//! questions, accounts, limits, and archive, and saving the chats.
//!
//! The logic runs on one thread and reaches everything else through [`context`]: its own state, the
//! clock, tasks, and the editor ([`host`]). A program without an editor implements the same traits
//! and leaves out what it does not have.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[cfg(test)]
extern crate self as creso_chats;

pub mod account_usage;
pub mod agent_panel;
pub mod agent_registry;
pub mod clients;
pub mod context;
pub mod host;
pub mod model_catalog;
pub mod reset_credits;
pub mod revision;
#[cfg(test)]
mod scenario_driver;
#[cfg(test)]
mod scenarios;
#[cfg(test)]
mod testing;
pub use creso_chats_client::words;
