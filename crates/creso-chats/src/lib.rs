//! Agents and chats without a user interface: starting and stopping agents, their turns, queues,
//! questions, accounts, limits, and archive, and saving the chats.
//!
//! The logic runs on one thread and reaches everything else through [`context`]: its own state, the
//! clock, and tasks. What belongs to the editors that are connected is in [`editors`].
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
pub mod editors;
pub mod external_import;
pub mod history;
pub mod manager;
pub mod model_catalog;
pub mod phone;
pub mod program;
pub mod reset_credits;
pub mod revision;
#[cfg(test)]
mod scenario_driver;
#[cfg(test)]
mod scenarios;
#[cfg(test)]
mod testing;
pub mod tools;
pub use creso_chats_client::words;
