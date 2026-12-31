//! Protocol payloads for discovering, scanning, importing, and undoing external tool chats.

use std::path::PathBuf;

use creso_agents::ExternalTool;
use serde::{Deserialize, Serialize};

/// Commands for discovering, scanning, importing, and undoing external tool chats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportCommand {
    /// Discover local project folders in Claude Code, Codex, and Antigravity.
    DiscoverProjects,
    /// Scan external tools for unimported chats of a local project.
    ScanChats { project: PathBuf },
    /// Import external chats into a local project's archive (`selection: None` imports all).
    ImportChats {
        project: PathBuf,
        selection: Option<Vec<ExternalChatKey>>,
    },
    /// Remove chats from an earlier import, keeping any the user has continued since.
    UndoImport {
        project: PathBuf,
        chats: Vec<UndoImportChat>,
    },
}

/// A local project folder discovered in Claude Code, Codex, or Antigravity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalProject {
    pub path: PathBuf,
    pub name: String,
    pub tools: Vec<ExternalTool>,
    pub chat_count: usize,
    pub last_used_secs: u64,
}

/// Identifies one external chat to import.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExternalChatKey {
    pub tool: ExternalTool,
    pub external_id: String,
}

/// Metadata for one unimported external chat shown in the import dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalChatCandidate {
    pub tool: ExternalTool,
    pub external_id: String,
    pub title: String,
    pub updated_at_secs: u64,
}

/// Result of scanning external tools for unimported chats of one local project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalChatScan {
    pub chats: Vec<ExternalChatCandidate>,
    /// Chats found for this project that could not be read (e.g. Antigravity without transcript).
    pub unreadable: usize,
}

/// Record of one chat created by an import batch (used to summarize and undo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedChatRecord {
    pub chat_id: String,
    pub tool: ExternalTool,
    pub message_count: usize,
}

/// Result of importing external chats into one local project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportChatsReport {
    pub project: PathBuf,
    pub imported: Vec<ImportedChatRecord>,
    pub unreadable: usize,
}

/// Target chat for undoing a previous import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoImportChat {
    pub chat_id: String,
    pub message_count: usize,
}

/// Result of undoing an import batch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoImportReport {
    pub removed: usize,
    /// Chats kept because the user continued them after the import.
    pub kept: usize,
    /// Chats whose deletion failed and can be retried.
    #[serde(default)]
    pub failed: usize,
    /// Only these entries remain in the retry notice.
    #[serde(default)]
    pub failed_chat_ids: Vec<String>,
}
