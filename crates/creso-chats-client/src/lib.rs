//! What a program needs to show chats that other code runs: the data it gets, the words for it, and
//! nothing of the logic behind it.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

mod about;
pub mod account_menu;
pub mod asks;
pub mod away;
pub mod chat;
pub mod clis;
pub mod clock;
pub mod computers;
pub mod connection;
pub mod copy;
pub mod credits;
pub mod ephemeral;
mod instant;
pub mod line;
pub mod mcp;
pub mod models;
pub mod project;
pub mod protocol;
pub mod remote;
pub mod store;
pub mod target;
pub mod turns;
pub mod words;
