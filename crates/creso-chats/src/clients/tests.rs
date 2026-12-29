//! Clients that talk to the logic the way another program would: everything as JSON.

pub(super) mod client;
pub(super) mod connections;
mod projects;
mod scenario_driver;
/// The scenarios once more: every call is a command, and after each step the copy of a client
/// has to be the state of the logic.
#[path = "../scenarios/mod.rs"]
#[expect(
    clippy::duplicate_mod,
    reason = "the same scenarios with another driver"
)]
mod scenarios;
mod terminals;
mod transcripts;
mod unattended;
mod windows;
