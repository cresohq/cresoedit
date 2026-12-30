//! Agent chats read CresoEdit's settings and propose setup changes through the built-in MCP
//! server (`get_settings`, `open_settings`, `propose_changes`); the user confirms them in one
//! dialog.
//!
//! The checks, the dialog's state, and the edits are pure (`validate`, `proposal`, `edits`,
//! `read`); `bridge` gathers the live state on the UI thread, `dialog` shows a proposal, `open`
//! keeps the open ones for the chat logic and phones, and `apply` carries out the checked rows.

mod apply;
mod bridge;
mod context;
mod dialog;
mod edits;
mod jsonc_object;
mod open;
mod plan;
mod proposal;
mod read;
mod validate;

use creso_chats_client::protocol::{SetupAnswer, SetupQuestion};
use creso_kit::{App, Task};

pub(crate) use bridge::{open_settings, propose, settings};
pub(crate) use context::DiskState;
pub(crate) use open::{close_all, ended_managers};

/// Answers what the chat logic asks about the proposal `id`.
pub(crate) fn answer(id: String, question: SetupQuestion, cx: &mut App) -> Task<SetupAnswer> {
    match question {
        SetupQuestion::Show { caller, arguments } => {
            crate::creso_mcp::setup::show(id, caller, arguments, cx)
        }
        question => open::ask(id, question, cx),
    }
}

#[cfg(test)]
mod tests;
