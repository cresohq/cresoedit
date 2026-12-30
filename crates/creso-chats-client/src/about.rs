//! What a program tells the logic about itself, as far as it is the same for every program.

use creso_agents::creso_mcp::ToolAccess;
use creso_core::AppConfig;
use creso_core::child_env::{is_private, is_same_name};
use creso_core::search_path::enriched_path;

use crate::protocol::{ChatSettings, Env};

impl ChatSettings {
    /// What the logic follows of the settings of the user.
    #[must_use]
    pub fn of(config: &AppConfig) -> Self {
        Self {
            planned_messages: config.planned_messages_enabled,
            auto_update_clis: config.auto_update_agent_clis,
            continue_after_limit: config.continue_after_usage_limit,
            handoff_files: config.handoff_changed_files && config.local_history.enabled,
            delegation: config.agent_delegation.clone(),
            history: config.local_history,
            lower_priority: config.agent_lower_priority,
            notify_questions: config.notify_agent_questions,
            file_mentions: config.agent_file_mentions,
            prompt_suggestions: config.agent_prompt_suggestions,
            skills: config.prompt_skills.clone(),
            remote: config.remote.clone(),
            read_aloud: config.read_aloud,
            keep_awake: config.keep_awake,
            tools: tool_groups(config),
        }
    }
}

/// The tool groups `config` turns on: the read-only tools, delegation (with at least one allowed
/// target), proposing setup changes (only on top of the read-only tools), and proposing MCP
/// servers (only on top of proposing).
fn tool_groups(config: &AppConfig) -> ToolAccess {
    let propose = config.cresoedit_mcp_server && config.agent_setup_changes;
    ToolAccess {
        inspect: config.cresoedit_mcp_server,
        delegate: config.agent_delegation.is_active(),
        propose,
        propose_mcp: propose && config.agent_setup_mcp_servers,
    }
}

impl Env {
    /// The environment of this program, with the install folders in `PATH`. Blocks.
    #[must_use]
    pub fn own() -> Self {
        let variables = std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        });
        // The tokens and the `AppImage` belong to this start of the program alone.
        let shared = |name: &str| !is_same_name(name, "PATH") && !is_private(name);
        let mut variables: Vec<_> = variables.filter(|(name, _)| shared(name)).collect();
        let path = enriched_path().to_string_lossy().into_owned();
        variables.push((String::from("PATH"), path));
        Self(variables)
    }
}
