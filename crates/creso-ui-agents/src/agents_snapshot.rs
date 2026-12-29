//! What the built-in MCP server tells agents about the other chats. It names every chat of the
//! loaded projects, also those no window shows.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::AgentRunState;
use creso_agents::creso_mcp::model::{AgentSnapshotEntry, AgentStatus};
use creso_chats::agent_registry::AgentRegistry;
use creso_kit::App;

use crate::editor::AppChats as _;

/// A number that differs when [`snapshot`] would; `None` without the chat logic. Allocates
/// nothing.
#[must_use]
pub fn revision(cx: &App) -> Option<u64> {
    cx.chat_state::<AgentRegistry>().map(revision_of)
}

/// All chats of the loaded projects.
#[must_use]
pub fn snapshot(cx: &App) -> Arc<[AgentSnapshotEntry]> {
    cx.chat_state::<AgentRegistry>()
        .map_or_else(|| Arc::from([]), build)
}

fn revision_of(reg: &AgentRegistry) -> u64 {
    let mut hasher = DefaultHasher::new();
    reg.workspaces.len().hash(&mut hasher);
    for (root, rt) in &reg.workspaces {
        root.hash(&mut hasher);
        rt.sessions.len().hash(&mut hasher);
        for session in &rt.sessions {
            session.chat_id.hash(&mut hasher);
            session.title.hash(&mut hasher);
            session.provider.hash(&mut hasher);
            session.selected_model.hash(&mut hasher);
            std::mem::discriminant(&session.run_state).hash(&mut hasher);
            session
                .has_background_work(SystemTime::now())
                .hash(&mut hasher);
            session.cwd.hash(&mut hasher);
            session.ephemeral.hash(&mut hasher);
            session.opened_at_ms.hash(&mut hasher);
            session.messages.len().hash(&mut hasher);
            for msg in &session.messages {
                msg.tool_calls.len().hash(&mut hasher);
                for call in &msg.tool_calls {
                    call.name.hash(&mut hasher);
                    call.summary.hash(&mut hasher);
                    std::mem::discriminant(&call.status).hash(&mut hasher);
                    call.touched_files.hash(&mut hasher);
                }
                if let Some(cp) = &msg.checkpoint {
                    for path in cp.changed_paths() {
                        path.hash(&mut hasher);
                    }
                }
            }
            rt.saved.used_at(&session.chat_id).hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn build(reg: &AgentRegistry) -> Arc<[AgentSnapshotEntry]> {
    let mut entries = Vec::new();
    for (root, rt) in &reg.workspaces {
        for session in &rt.sessions {
            let status = map_run_state(
                session.run_state,
                session.has_background_work(SystemTime::now()),
            );
            let stored_updated = rt.saved.used_at(&session.chat_id).unwrap_or_default();
            let opened_secs = session.opened_at_ms / 1000;
            // Do not bake `now_secs` into the cached snapshot; `filter_and_format_agents` applies
            // live timestamps for active sessions on each call.
            let updated_at_secs = stored_updated.max(opened_secs);
            let edited_files = session
                .edited_files()
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            entries.push(AgentSnapshotEntry {
                chat_id: session.chat_id.clone(),
                title: session.title.clone(),
                provider: session.provider.display_name().to_owned(),
                model: session.selected_model.clone(),
                status,
                project_root: root.clone(),
                cwd: session.cwd.clone(),
                // Branch is resolved fresh from `.git/HEAD` on the background worker thread.
                branch: None,
                edited_files,
                updated_at_secs,
                archived: false,
                ephemeral: session.ephemeral,
            });
        }
    }
    Arc::from(entries)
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
