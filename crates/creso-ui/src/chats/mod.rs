//! Connects the chats to the windows and app services that own their UI.

pub(crate) mod windows;

use creso_chats_client::protocol::{ChatSettings, EditorState};
use creso_core::AppConfig;
use creso_kit::App;
use creso_ui_agents::chats;
use creso_ui_agents::editor::AgentHost;

use crate::app_state::AppState;
use crate::environments::EnvironmentRegistry;

pub(crate) fn install(cx: &mut App) {
    cx.set_global(AgentHost {
        config: |cx| cx.try_global::<AppState>().map(|app| &app.config),
        state,
        call_tool: crate::creso_mcp::call,
        setup: crate::agent_setup::answer,
        close_setup: crate::agent_setup::close_all,
        restore_cwd: |project, cwd, title, cx| {
            creso_ui_pilot::pilot::chat_cwd_restore(
                project,
                cwd,
                title,
                creso_ui_git::pull_requests::prepare_fix_worktree,
                cx,
            )
        },
        record_turn_activity: crate::local_history::record_turn_activity,
        chat_file_changes: crate::local_history::chat_file_changes,
        unsaved_files: windows::unsaved_files,
        chats_applied: windows::chats_applied,
        refused: windows::show_refusal,
        for_phone: crate::remote_bridge::for_phone,
    });
    cx.observe_global::<EnvironmentRegistry>(chats::about_changed)
        .detach();
}

/// What the chat logic has to know about the app.
fn state(cx: &App) -> EditorState {
    let (servers, project_servers) = crate::extension_mcp::offered(cx);
    let app = cx.try_global::<AppState>();
    let mut state = EditorState {
        settings: app.map_or_default(|app| settings(&app.config)),
        environments: crate::environments::for_agents(cx),
        servers,
        project_servers,
        windowless: app.is_some_and(|app| app.windows.is_empty()),
        ..EditorState::default()
    };
    crate::remote_bridge::RemoteService::fill(&mut state, cx);
    state
}

fn settings(config: &AppConfig) -> ChatSettings {
    ChatSettings {
        planned_messages: config.planned_messages_enabled,
        auto_update_clis: config.auto_update_agent_clis,
        continue_after_limit: config.continue_after_usage_limit,
        handoff_files: config.handoff_changed_files && config.local_history.enabled,
        delegation: config.agent_delegation.clone(),
        history: config.local_history,
        lower_priority: config.agent_lower_priority,
        notify_questions: config.notify_agent_questions,
        file_mentions: config.agent_file_mentions,
        skills: config.prompt_skills.clone(),
        remote: config.remote.clone(),
        read_aloud: config.read_aloud,
        keep_awake: config.keep_awake,
        tools: crate::creso_mcp::groups_from_config(config),
    }
}
