//! Remote Companion snapshot extraction and command execution for one [`CresoWorkspace`].

use std::path::Path;

use creso_agents::{
    ALL_PROVIDERS, AgentProfilesConfig, AgentRunState, ProviderId, SessionLaunchSpec, StoredChat,
};
use creso_remote::{
    ChatDetailDto, ChatSummaryDto, ProfileOptionDto, ProviderOptionDto, QueuedPromptDto,
    RemoteCommand, RemoteRunState, WorkspaceOverviewDto, WorkspaceSnapshot, git_dirty_count,
    git_overview_from_summary,
};
use gpui_kit::{Context, Window};
use tracing::info;

use super::view::AgentSessionUi;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// Builds a complete remote-serializable snapshot of this workspace's active/archived chats,
    /// provider options, and lightweight Git status.
    pub(crate) fn snapshot_for_remote(
        &self,
        workspace_id: &str,
        shared_profiles: Option<&AgentProfilesConfig>,
    ) -> WorkspaceSnapshot {
        let profiles = shared_profiles.unwrap_or(&self.agents.profiles);
        let root_path = self.active_agent_cwd();
        let name = workspace_display_name(&root_path);

        let mut indexed_active: Vec<(usize, ChatDetailDto)> = Vec::new();
        let mut working_count = 0_usize;
        let mut approval_count = 0_usize;
        let mut error_count = 0_usize;

        for (idx, session) in self.agents.visible_sessions().enumerate() {
            if !profiles.is_provider_enabled(session.state.provider) {
                continue;
            }
            match session.state.run_state {
                AgentRunState::Connecting | AgentRunState::Working => {
                    working_count = working_count.saturating_add(1);
                }
                AgentRunState::WaitingForApproval => {
                    approval_count = approval_count.saturating_add(1);
                }
                AgentRunState::Error => {
                    error_count = error_count.saturating_add(1);
                }
                AgentRunState::Idle => {}
            }
            let persisted_ts = self
                .agents
                .chat_store
                .chats
                .iter()
                .find(|stored| stored.id == session.state.chat_id)
                .map_or(0, |stored| stored.updated_at_secs);
            indexed_active.push((
                idx,
                session_to_chat_detail(workspace_id, session, persisted_ts),
            ));
        }

        let active_chats = sort_active_chats_newest_first(indexed_active);

        let archived_chats: Vec<ChatDetailDto> = self
            .agents
            .visible_archived_chats()
            .filter(|stored| profiles.is_provider_enabled(stored.provider))
            .map(|stored| stored_chat_to_detail(workspace_id, stored))
            .collect();

        let git = self.git_summary.as_ref().map(git_overview_from_summary);
        let git_branch = git
            .as_ref()
            .filter(|g| g.is_repo && !g.branch.is_empty())
            .map(|g| g.branch.clone());
        let git_dirty = git.as_ref().map_or(0, git_dirty_count);

        let providers = self.remote_provider_options(profiles);

        let overview = WorkspaceOverviewDto {
            id: workspace_id.to_owned(),
            name,
            path: root_path.display().to_string(),
            active_chat_count: active_chats.len(),
            archived_chat_count: archived_chats.len(),
            working_count,
            approval_count,
            error_count,
            git_branch,
            git_dirty_count: git_dirty,
        };

        WorkspaceSnapshot {
            overview: Some(overview),
            root_path,
            active_chats,
            archived_chats,
            git,
            providers,
        }
    }

    /// Executes a command originating from a paired mobile companion client against this workspace.
    pub(crate) fn handle_remote_command(
        &mut self,
        cmd: RemoteCommand,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match cmd {
            RemoteCommand::SendPrompt {
                chat_id, prompt, ..
            } => self.remote_send_prompt(&chat_id, &prompt, cx),
            RemoteCommand::SendQueuedPromptNow {
                chat_id,
                prompt_id,
                allow_plan_rejection,
                ..
            } => {
                if let Some(local_id) = self.find_local_id_by_chat_id(&chat_id)
                    && self.agents.session(local_id).is_some_and(|session| {
                        allow_plan_rejection || session.state.pending_plan.is_none()
                    })
                {
                    self.send_queued_prompt_now(local_id, prompt_id, cx);
                }
            }
            RemoteCommand::CancelTurn { chat_id, .. } => {
                if let Some(local_id) = self.find_local_id_by_chat_id(&chat_id) {
                    self.cancel_agent_turn(local_id, cx);
                }
            }
            RemoteCommand::RespondPermission {
                chat_id,
                request_id,
                option_id,
                ..
            } => {
                if let Some(local_id) = self.find_local_id_by_chat_id(&chat_id) {
                    self.respond_agent_permission(local_id, request_id, option_id, cx);
                }
            }
            RemoteCommand::RespondPlan {
                chat_id, accepted, ..
            } => {
                if let Some(local_id) = self.find_local_id_by_chat_id(&chat_id) {
                    self.respond_agent_plan(local_id, accepted, cx);
                }
            }
            RemoteCommand::SetConfigOption {
                chat_id,
                option_id,
                value,
                ..
            } => {
                if let Some(local_id) = self.find_local_id_by_chat_id(&chat_id) {
                    let live_id = self.ensure_agent_session_connected(local_id, cx);
                    self.set_agent_config_option(live_id, option_id, value, cx);
                }
            }
            RemoteCommand::CreateChat {
                provider,
                profile_id,
                model_id,
                initial_prompt,
                ..
            } => {
                self.remote_create_chat(
                    provider,
                    profile_id.as_deref(),
                    model_id,
                    initial_prompt.as_deref(),
                    cx,
                );
            }
            RemoteCommand::RestoreArchivedChat { chat_id, .. } => {
                self.restore_archived_chat(&chat_id, window, cx);
            }
            RemoteCommand::ArchiveChat { chat_id, .. } => {
                if let Some(local_id) = self.find_local_id_by_chat_id(&chat_id) {
                    self.archive_agent_session(local_id, cx);
                }
            }
            RemoteCommand::RefreshGit { .. } => {
                self.refresh_git_async(window, cx);
            }
        }
    }

    fn find_local_id_by_chat_id(&self, chat_id: &str) -> Option<creso_agents::LocalSessionId> {
        self.agents
            .visible_sessions()
            .find(|session| session.state.chat_id == chat_id)
            .map(|session| session.state.local_id)
    }

    fn remote_send_prompt(&mut self, chat_id: &str, prompt: &str, cx: &mut Context<'_, Self>) {
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(local_id) = self.find_local_id_by_chat_id(chat_id) else {
            return;
        };
        let live_id = self.ensure_agent_session_connected(local_id, cx);
        let should_queue = self
            .agents
            .session(live_id)
            .is_some_and(|session| session.state.run_state.is_busy());
        if should_queue {
            if let Some(session) = self.agents.session_mut(live_id) {
                session
                    .state
                    .prompt_queue
                    .enqueue(trimmed.to_owned(), Vec::new());
            }
        } else {
            let _ = self.dispatch_agent_prompt(live_id, trimmed, &[], cx);
        }
        cx.notify();
    }

    fn remote_create_chat(
        &mut self,
        provider: ProviderId,
        profile_id: Option<&str>,
        model_id: Option<String>,
        initial_prompt: Option<&str>,
        cx: &mut Context<'_, Self>,
    ) {
        self.sync_shared_agent_profiles(cx);
        if !self.agents.profiles.is_provider_enabled(provider) {
            return;
        }
        let Some(binary) = self.resolve_provider_binary(provider) else {
            self.set_error(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
            ));
            cx.notify();
            return;
        };

        let profile = profile_id
            .and_then(|id| self.agents.profiles.profile_by_id(id))
            .or_else(|| self.agents.profiles.active_profile(provider))
            .cloned();
        let cwd = self.active_agent_cwd();
        let initial_model = model_id.filter(|m| !m.trim().is_empty()).or_else(|| {
            self.agents
                .profiles
                .preferred_model_for_workspace(&cwd, provider)
                .map(ToOwned::to_owned)
        });
        let initial_config = self
            .agents
            .profiles
            .preferred_config_for_workspace(&cwd, provider);
        let approval_mode = self.agents.profiles.approval_mode_for_workspace(&cwd);
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: cwd.clone(),
            resume_remote_id: None,
            initial_model: initial_model.clone(),
            initial_config,
            approval_mode,
            codex_network_access: self.agents.profiles.codex_network_access,
            oneshot_text: false,
        };

        match self.agents.hub.spawn_session(spec) {
            Ok(local_id) => {
                let chat_id = self.agents.alloc_chat_id(provider);
                let title = self.agents.chat_store.next_chat_title();
                let mut ui = AgentSessionUi::new(
                    local_id,
                    chat_id,
                    cwd,
                    provider,
                    profile.as_ref(),
                    initial_model,
                    title,
                );
                if let Some(prompt) = initial_prompt.map(str::trim).filter(|s| !s.is_empty()) {
                    ui.state.prompt_queue.enqueue(prompt.to_owned(), Vec::new());
                }
                self.agents.sessions.push(ui);
                self.agents.active_session = Some(local_id);
                self.ensure_working_timer_running(cx);
                info!(local_id, provider = %provider, "Spawned agent session via remote companion");
            }
            Err(err) => {
                self.set_error(format!(
                    "Failed to start {}: {err}",
                    provider.display_name()
                ));
            }
        }
        cx.notify();
    }

    fn remote_provider_options(&self, profiles: &AgentProfilesConfig) -> Vec<ProviderOptionDto> {
        let cwd = self.active_agent_cwd();
        ALL_PROVIDERS
            .iter()
            .copied()
            .filter(|&provider| profiles.is_provider_enabled(provider))
            .map(|provider| {
                let installed = self.resolve_provider_binary(provider).is_some();
                let mut profile_opts: Vec<ProfileOptionDto> = profiles
                    .profiles_for(provider)
                    .into_iter()
                    .map(|p| ProfileOptionDto {
                        id: Some(p.id.clone()),
                        label: p.label.clone(),
                    })
                    .collect();
                if profile_opts.is_empty() {
                    profile_opts.push(ProfileOptionDto {
                        id: None,
                        label: String::from("Default"),
                    });
                }
                ProviderOptionDto {
                    provider,
                    display_name: provider.display_name().to_owned(),
                    installed,
                    profiles: profile_opts,
                    default_model: profiles
                        .preferred_model_for_workspace(&cwd, provider)
                        .map(ToOwned::to_owned),
                }
            })
            .collect()
    }
}

fn session_to_chat_detail(
    workspace_id: &str,
    session: &AgentSessionUi,
    updated_at_secs: u64,
) -> ChatDetailDto {
    let st = &session.state;

    let summary = ChatSummaryDto {
        chat_id: st.chat_id.clone(),
        workspace_id: workspace_id.to_owned(),
        provider: st.provider,
        provider_label: st.provider.display_name().to_owned(),
        profile_label: st.profile_label.clone(),
        title: st.title.clone(),
        selected_model: st.selected_model.clone(),
        run_state: RemoteRunState::from(st.run_state),
        has_pending_permission: st.pending_permission.is_some(),
        has_pending_plan: st.pending_plan.is_some(),
        archived: false,
        message_count: st.messages.len(),
        updated_at_secs,
        last_error: st.last_error.clone(),
    };

    ChatDetailDto {
        summary,
        messages: st.messages.iter().map(|m| (**m).clone()).collect(),
        models: st.models.clone(),
        config_options: st.config_options.clone(),
        pending_permission: st.pending_permission.clone(),
        pending_plan: st.pending_plan.clone(),
        queued_prompts: st.prompt_queue.iter().map(|q| q.text.clone()).collect(),
        queue_items: QueuedPromptDto::from_queue(&st.prompt_queue, st.send_now),
        usage: st.usage.clone(),
    }
}

fn stored_chat_to_detail(workspace_id: &str, stored: &StoredChat) -> ChatDetailDto {
    let summary = ChatSummaryDto {
        chat_id: stored.id.clone(),
        workspace_id: workspace_id.to_owned(),
        provider: stored.provider,
        provider_label: stored.provider.display_name().to_owned(),
        profile_label: stored.profile_label.clone(),
        title: stored.title.clone(),
        selected_model: stored.model_id.clone(),
        run_state: RemoteRunState::Idle,
        has_pending_permission: false,
        has_pending_plan: false,
        archived: true,
        message_count: stored.messages.len(),
        updated_at_secs: stored.updated_at_secs,
        last_error: None,
    };

    ChatDetailDto {
        summary,
        messages: stored.messages.iter().map(|m| (**m).clone()).collect(),
        models: Vec::new(),
        config_options: Vec::new(),
        pending_permission: None,
        pending_plan: None,
        queued_prompts: Vec::new(),
        queue_items: Vec::new(),
        usage: stored.usage.clone(),
    }
}

/// Orders active chats with the most recently updated / newest chats at the top for mobile lists.
///
/// Brand-new sessions not yet persisted (`updated_at_secs == 0`) sort above older idle sessions
/// using their creation order (higher index first).
fn sort_active_chats_newest_first(mut indexed: Vec<(usize, ChatDetailDto)>) -> Vec<ChatDetailDto> {
    indexed.sort_by(|(idx_a, a), (idx_b, b)| {
        let key_a = (
            a.summary.updated_at_secs == 0,
            a.summary.updated_at_secs,
            *idx_a,
        );
        let key_b = (
            b.summary.updated_at_secs == 0,
            b.summary.updated_at_secs,
            *idx_b,
        );
        key_b.cmp(&key_a)
    });
    indexed.into_iter().map(|(_, chat)| chat).collect()
}

/// Extracts a short readable project name from a workspace root path.
pub(crate) fn workspace_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map_or_else(|| path.display().to_string(), ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use creso_agents::{ProviderId, UsageSnapshot};
    use creso_remote::{ChatDetailDto, ChatSummaryDto, RemoteRunState};

    use super::{sort_active_chats_newest_first, workspace_display_name};

    fn dummy_chat(id: &str, updated_at_secs: u64) -> ChatDetailDto {
        ChatDetailDto {
            summary: ChatSummaryDto {
                chat_id: id.to_owned(),
                workspace_id: String::from("w-1"),
                provider: ProviderId::Codex,
                provider_label: String::from("Codex"),
                profile_label: String::from("Default"),
                title: id.to_owned(),
                selected_model: None,
                run_state: RemoteRunState::Idle,
                has_pending_permission: false,
                has_pending_plan: false,
                archived: false,
                message_count: 1,
                updated_at_secs,
                last_error: None,
            },
            messages: Vec::new(),
            models: Vec::new(),
            config_options: Vec::new(),
            pending_permission: None,
            pending_plan: None,
            queued_prompts: Vec::new(),
            queue_items: Vec::new(),
            usage: UsageSnapshot::default(),
        }
    }

    #[test]
    fn workspace_display_name_prefers_folder_basename() {
        assert_eq!(
            workspace_display_name(Path::new("/Users/dev/cresoedit")),
            "cresoedit"
        );
        assert_eq!(workspace_display_name(Path::new("/")), "/");
    }

    #[test]
    fn active_chats_sort_most_recent_and_brand_new_first() {
        let sorted = sort_active_chats_newest_first(vec![
            (0, dummy_chat("oldest", 100)),
            (1, dummy_chat("recent", 500)),
            (2, dummy_chat("mid", 300)),
            (3, dummy_chat("brand-new", 0)),
        ]);
        let ids: Vec<&str> = sorted.iter().map(|c| c.summary.chat_id.as_str()).collect();
        assert_eq!(ids, vec!["brand-new", "recent", "mid", "oldest"]);
    }
}
