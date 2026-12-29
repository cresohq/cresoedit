//! What the chats need from the editor above.

use std::path::Path;

use creso_agents::CwdRestore;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_chats_client::copy::Applied;
use creso_chats_client::protocol::{EditorState, McpToken};
use creso_chats_client::words::ChatError;
use creso_core::AppConfig;
use creso_history::ChatFileChange;
use creso_kit::{App, Global};

pub use creso_chats_client::turns::TurnActivity;

/// The parts of the editor that crates above this one provide.
#[derive(Debug, Clone, Copy)]
pub struct AgentHost {
    /// The settings, for the views of the chats.
    pub config: fn(&App) -> Option<&AppConfig>,
    /// What the logic has to know, without accounts, folders that move, and connections.
    pub state: fn(&App) -> EditorState,
    pub allow_tools: fn(McpToken, CallerIdentity, &App),
    pub revoke_tools: fn(&Path, &str, &App),
    pub restore_cwd: fn(&Path, &Path, &str, &App) -> Option<CwdRestore>,
    pub record_turn_activity: fn(TurnActivity, &Path, &mut App),
    pub chat_file_changes: fn(&Path, &str, &mut App) -> creso_kit::Task<Vec<ChatFileChange>>,
    /// The copy of the chats changed ([`crate::chats`]).
    pub chats_applied: fn(&Applied, &mut App),
    /// Something the user did in a project was refused.
    pub refused: fn(&Path, &ChatError, &mut App),
}

impl Global for AgentHost {}

impl AgentHost {
    /// Reads the app integration when installed.
    pub fn get(cx: &App) -> Option<Self> {
        cx.try_global::<Self>().copied()
    }
}
