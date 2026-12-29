//! Agent chats read CresoEdit's settings and propose setup changes through the built-in MCP
//! server (`get_settings`, `open_settings`, `propose_changes`); the user confirms them in one
//! dialog.
//!
//! The checks, the dialog's state, and the edits are pure (`validate`, `proposal`, `edits`,
//! `read`); `bridge` gathers the live state on the UI thread, `dialog` shows a proposal, and
//! `apply` carries out the checked rows.

mod apply;
mod bridge;
mod context;
mod dialog;
mod edits;
mod jsonc_object;
mod plan;
mod proposal;
mod read;
mod validate;

pub(crate) use bridge::{open_settings, propose, settings};
pub(crate) use context::DiskState;

#[cfg(test)]
mod tests;
