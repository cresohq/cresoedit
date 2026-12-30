//! What an agent gets besides its own tools when it starts.

use std::path::Path;

use creso_agents::SessionLaunchSpec;
use creso_chats_client::mcp::{DelegationTools, SessionMcp};

use crate::agent_registry::AgentRegistry;
use crate::context::Cx;

/// Adds the MCP servers and the guidance for delegation to `spec`.
pub(crate) fn attach(
    spec: &mut SessionLaunchSpec,
    project: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &Cx<'_>,
) -> SessionMcp {
    let delegates = AgentRegistry::chat_delegation_enabled(project, chat_id, cx);
    attach_with(spec, project, run_cwd, chat_id, delegates, cx)
}

/// Like [`attach`], for a chat that is not there yet.
pub(crate) fn attach_with(
    spec: &mut SessionLaunchSpec,
    project: &Path,
    run_cwd: &Path,
    chat_id: &str,
    delegates: bool,
    cx: &Cx<'_>,
) -> SessionMcp {
    let mut mcp = cx.attach_mcp(spec, project, run_cwd, chat_id, delegates);
    if mcp.delegation_tools.attached()
        && let Some(guidance) = AgentRegistry::launch_guidance(spec.provider, cx)
    {
        spec.system_instructions = Some(guidance);
        // Codex only applies it when it could read its own configuration, so its first
        // message still carries the guidance; Claude always gets it.
        if spec.provider == creso_agents::ProviderId::Claude {
            mcp.delegation_tools = DelegationTools::Guided;
        }
    }
    mcp
}
