//! What the chats need from the editor above.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use creso_agents::CwdRestore;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_chats_client::copy::Applied;
use creso_chats_client::protocol::{EditorState, SetupAnswer, SetupQuestion};
use creso_chats_client::words::ChatError;
use creso_core::AppConfig;
use creso_history::ChatFileChange;
use creso_kit::{App, Global, Task};
use creso_remote::RemoteCommand;
use serde_json::Value;

pub use creso_chats_client::turns::TurnActivity;

/// What an agent reads that called a tool: a result, or why there is none.
pub type ToolAnswer = Task<Result<String, String>>;

/// The parts of the editor that crates above this one provide.
#[derive(Debug, Clone, Copy)]
pub struct AgentHost {
    /// The settings, for the views of the chats.
    pub config: fn(&App) -> Option<&AppConfig>,
    /// What the logic has to know, without accounts, folders that move, and connections.
    pub state: fn(&App) -> EditorState,
    /// Answers a tool of the built-in MCP server that only an editor has.
    pub call_tool: fn(CallerIdentity, String, Value, &mut App) -> ToolAnswer,
    /// Answers a question about the setup changes that an agent proposed under a name.
    pub setup: fn(String, SetupQuestion, &mut App) -> Task<SetupAnswer>,
    /// The logic is gone: closes every proposal of setup changes.
    pub close_setup: fn(&mut App),
    pub restore_cwd: fn(&Path, &Path, &str, &App) -> Option<CwdRestore>,
    pub record_turn_activity: fn(TurnActivity, &Path, &mut App),
    pub chat_file_changes: fn(&Path, &str, &mut App) -> Task<Vec<ChatFileChange>>,
    /// Open files with changes that are not saved, in all windows.
    pub unsaved_files: fn(&App) -> BTreeSet<PathBuf>,
    /// Whether the user has the chat open in the active window.
    pub is_chat_watched: fn(&Path, &str, &mut App) -> bool,
    /// Does what a phone asks for and only an editor can.
    pub for_phone: fn(RemoteCommand, &mut App),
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
