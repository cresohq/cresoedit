//! What the built-in MCP server tells agents about the other chats. It names every chat of the
//! loaded projects, also those no window shows.

use creso_agents::AgentRunState;
use creso_agents::creso_mcp::model::{AgentSnapshotEntry, AgentStatus};

use super::AgentRegistry;
use crate::context::ReadCx;

impl AgentRegistry {
    /// All chats of the loaded projects.
    #[must_use]
    pub fn agents_snapshot(cx: &ReadCx<'_>) -> Vec<AgentSnapshotEntry> {
        let now = cx.time();
        let mut entries = Vec::new();
        let Some(registry) = cx.try_global::<Self>() else {
            return entries;
        };
        for (root, runtime) in &registry.workspaces {
            for session in &runtime.sessions {
                let saved = runtime.saved.used_at(&session.chat_id).unwrap_or_default();
                let edited = session.edited_files().into_iter();
                entries.push(AgentSnapshotEntry {
                    chat_id: session.chat_id.clone(),
                    title: session.title.clone(),
                    provider: session.provider.display_name().to_owned(),
                    model: session.selected_model.clone(),
                    status: map_run_state(session.run_state, session.has_background_work(now)),
                    project_root: root.clone(),
                    cwd: session.cwd.clone(),
                    // Whoever asked reads it from `.git/HEAD`.
                    branch: None,
                    edited_files: edited
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect(),
                    updated_at_secs: saved.max(session.opened_at_ms / 1000),
                    archived: false,
                    ephemeral: session.ephemeral,
                });
            }
        }
        entries
    }
}

const fn map_run_state(state: AgentRunState, background: bool) -> AgentStatus {
    match state {
        AgentRunState::Connecting | AgentRunState::Working => AgentStatus::Working,
        AgentRunState::WaitingForApproval => AgentStatus::WaitingForApproval,
        AgentRunState::Idle if background => AgentStatus::Background,
        AgentRunState::Idle => AgentStatus::Idle,
        AgentRunState::Error => AgentStatus::Failed,
    }
}
