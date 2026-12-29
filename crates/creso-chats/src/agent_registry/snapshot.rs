//! Pure-Rust Remote Companion snapshot generation from [`WorkspaceAgentRuntime`].

use crate::words::ChatError;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::claude_mode::with_permission_option;
use creso_agents::{
    ALL_PROVIDERS, AgentProfilesConfig, AgentRunState, ApprovalMode, ArchivedChat, BackgroundWork,
    CliStatus, PendingUsageLimitContinue, ProviderId, WorkspaceChatStore, resolve_binary,
};
use creso_core::clock::unix_seconds;
use creso_remote::{
    ArchivedChatSnapshot, BackgroundTaskDto, BackgroundWakeupDto, ChatDetailDto, ChatSummaryDto,
    ProfileOptionDto, ProviderOptionDto, QueuedPromptDto, RemoteRunState, ScheduledPromptDto,
    UsageLimitDto, WorkspaceOverviewDto, WorkspaceSnapshot, git_dirty_count,
    git_overview_from_summary,
};

use super::runtime::WorkspaceAgentRuntime;
use crate::agent_panel::AgentSessionState;
pub use switch_options::{SwitchContext, chat_switch_options};

mod switch_options;

/// Builds a complete remote-serializable snapshot for a single workspace runtime.
///
/// Prefers `live_git` (from an open desktop window) when present and falls back to the
/// runtime's cached headless Git overview. Reuses cached archived chat DTOs via [`Arc`]
/// whenever the workspace's archive fingerprint is unchanged.
#[must_use]
pub fn build_workspace_snapshot(
    runtime: &mut WorkspaceAgentRuntime,
    context: SwitchContext<'_>,
    live_git: Option<&creso_git::RepoSummary>,
) -> WorkspaceSnapshot {
    let (profiles, cli_statuses) = (context.profiles, context.cli_statuses);
    let workspace_id = runtime.workspace_id.clone();
    let root_path = runtime.root_path.clone();
    let name = workspace_display_name(&root_path);

    let mut indexed_active: Vec<(usize, ChatDetailDto)> = Vec::new();
    let mut working_count = 0_usize;
    let mut approval_count = 0_usize;
    let mut error_count = 0_usize;

    let mut workspace_approval = None;
    for (idx, session) in runtime.visible_sessions(profiles).enumerate() {
        match session.run_state {
            AgentRunState::Connecting | AgentRunState::Working => {
                working_count = working_count.saturating_add(1);
            }
            AgentRunState::WaitingForApproval => {
                approval_count = approval_count.saturating_add(1);
            }
            AgentRunState::Error => {
                if session.usage_limit_continue.is_none() {
                    error_count = error_count.saturating_add(1);
                }
            }
            AgentRunState::Idle => {}
        }
        let persisted_ts = runtime
            .chat_store
            .chats
            .iter()
            .find(|stored| stored.id == session.chat_id)
            .map_or(0, |stored| stored.updated_at_secs);
        let approval = shown_approval_mode(session, &mut workspace_approval, &root_path, profiles);
        indexed_active.push((
            idx,
            ChatDetailDto {
                switch: Some(chat_switch_options(session, context)),
                ..session_to_chat_detail(
                    &workspace_id,
                    session,
                    persisted_ts,
                    approval,
                    context.now,
                )
            },
        ));
    }

    let active_chats = sort_active_chats_newest_first(indexed_active);
    let archived_chats = cached_archived_chat_dtos(runtime, profiles);

    let git = live_git
        .map(git_overview_from_summary)
        .or_else(|| runtime.git_cache.clone());
    let git_branch = git
        .as_ref()
        .filter(|g| g.is_repo && !g.branch.is_empty())
        .map(|g| g.branch.clone());
    let git_dirty = git.as_ref().map_or(0, git_dirty_count);

    let providers = remote_provider_options(&root_path, profiles, cli_statuses);

    let overview = WorkspaceOverviewDto {
        id: workspace_id,
        name,
        path: creso_ssh::path::plain(&root_path),
        active_chat_count: active_chats.len(),
        archived_chat_count: archived_chats.len(),
        working_count,
        approval_count,
        error_count,
        git_branch,
        git_dirty_count: git_dirty,
        window_open: runtime.is_window_open(),
        pinned: runtime.pinned_for_remote,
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

fn archived_chats_fingerprint(
    runtime: &WorkspaceAgentRuntime,
    profiles: &AgentProfilesConfig,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    for provider in ALL_PROVIDERS {
        profiles.is_provider_enabled(provider).hash(&mut hasher);
    }
    for stored in runtime.visible_archived_chats(profiles) {
        stored.hash_version(&mut hasher);
    }
    hasher.finish()
}

fn cached_archived_chat_dtos(
    runtime: &mut WorkspaceAgentRuntime,
    profiles: &AgentProfilesConfig,
) -> Arc<Vec<ArchivedChatSnapshot>> {
    let fp = archived_chats_fingerprint(runtime, profiles);
    if let Some((cached_fp, cached)) = &runtime.archived_dto_cache
        && *cached_fp == fp
    {
        return Arc::clone(cached);
    }
    let workspace_id = &runtime.workspace_id;
    let built = Arc::new(
        runtime
            .visible_archived_chats(profiles)
            .map(|stored| archived_chat_snapshot(workspace_id, stored))
            .collect(),
    );
    runtime.archived_dto_cache = Some((fp, Arc::clone(&built)));
    built
}

/// Zero-allocation fingerprint of a single workspace's Remote Companion state so periodic sync
/// ticks skip rebuilding and cloning snapshots whenever nothing changed.
pub fn hash_workspace_remote_state(
    runtime: &WorkspaceAgentRuntime,
    context: SwitchContext<'_>,
    live_git: Option<&creso_git::RepoSummary>,
    hasher: &mut DefaultHasher,
) {
    let (profiles, cli_statuses) = (context.profiles, context.cli_statuses);
    context.hash(hasher);
    runtime.workspace_id.hash(hasher);
    runtime.is_window_open().hash(hasher);
    runtime.pinned_for_remote.hash(hasher);
    (runtime.load_state as u8).hash(hasher);
    archived_chats_fingerprint(runtime, profiles).hash(hasher);

    for provider in ALL_PROVIDERS {
        let enabled = profiles.is_provider_enabled(provider);
        enabled.hash(hasher);
        if !enabled {
            continue;
        }
        cli_statuses
            .get(&provider)
            .and_then(|s| s.binary_path.as_ref())
            .is_some()
            .hash(hasher);
        profiles
            .preferred_model_for_workspace(&runtime.root_path, provider)
            .hash(hasher);
        for prof in profiles.profiles_for(provider) {
            prof.id.hash(hasher);
            prof.label.hash(hasher);
        }
    }

    hash_git_remote_state(live_git, runtime.git_cache.as_ref(), hasher);
    let mut workspace_approval = None;
    for session in runtime.visible_sessions(profiles) {
        hash_session_remote_state(session, context.now, hasher);
        switch_options::hash_session_switch_state(session, hasher);
        shown_approval_mode(
            session,
            &mut workspace_approval,
            &runtime.root_path,
            profiles,
        )
        .hash(hasher);
    }
}

/// The approval mode a chat's single permission control shows: only Claude chats show it in the
/// Companion. The workspace's mode is looked up once, on the first such chat, into `cached`.
fn shown_approval_mode(
    session: &AgentSessionState,
    cached: &mut Option<ApprovalMode>,
    root_path: &Path,
    profiles: &AgentProfilesConfig,
) -> Option<ApprovalMode> {
    (session.provider == ProviderId::Claude && !session.full_auto)
        .then(|| *cached.get_or_insert_with(|| profiles.approval_mode_for_workspace(root_path)))
}

fn hash_git_remote_state(
    live_git: Option<&creso_git::RepoSummary>,
    cached_git: Option<&creso_remote::GitOverviewDto>,
    hasher: &mut DefaultHasher,
) {
    if let Some(summary) = live_git {
        1_u8.hash(hasher);
        summary.branch.hash(hasher);
        summary.detached.hash(hasher);
        summary.upstream.hash(hasher);
        summary.ahead.hash(hasher);
        summary.behind.hash(hasher);
        summary.in_merge.hash(hasher);
        summary.in_rebase.hash(hasher);
        summary.staged.len().hash(hasher);
        summary.unstaged.len().hash(hasher);
        summary.untracked.len().hash(hasher);
        summary.conflicted.len().hash(hasher);
        for f in &summary.staged {
            f.path.hash(hasher);
            std::mem::discriminant(&f.kind).hash(hasher);
            f.is_submodule.hash(hasher);
        }
        for f in &summary.unstaged {
            f.path.hash(hasher);
            std::mem::discriminant(&f.kind).hash(hasher);
            f.is_submodule.hash(hasher);
        }
        for f in &summary.untracked {
            f.path.hash(hasher);
        }
        for f in &summary.conflicted {
            f.path.hash(hasher);
        }
    } else if let Some(git) = cached_git {
        2_u8.hash(hasher);
        git.is_repo.hash(hasher);
        git.branch.hash(hasher);
        git.detached.hash(hasher);
        git.upstream.hash(hasher);
        git.ahead.hash(hasher);
        git.behind.hash(hasher);
        git.in_merge.hash(hasher);
        git.in_rebase.hash(hasher);
        git.staged.len().hash(hasher);
        git.unstaged.len().hash(hasher);
        git.untracked.len().hash(hasher);
        git.conflicted.len().hash(hasher);
        for f in &git.staged {
            f.path.hash(hasher);
            f.badge.hash(hasher);
            f.is_submodule.hash(hasher);
        }
        for f in &git.unstaged {
            f.path.hash(hasher);
            f.badge.hash(hasher);
            f.is_submodule.hash(hasher);
        }
        for f in &git.untracked {
            f.path.hash(hasher);
        }
        for f in &git.conflicted {
            f.path.hash(hasher);
        }
    } else {
        0_u8.hash(hasher);
    }
}

fn hash_session_remote_state(
    session: &AgentSessionState,
    now: SystemTime,
    hasher: &mut DefaultHasher,
) {
    session.chat_id.hash(hasher);
    session.provider.hash(hasher);
    session.profile_label.hash(hasher);
    session.title.hash(hasher);
    session.marked.hash(hasher);
    session.selected_model.hash(hasher);
    std::mem::discriminant(&session.run_state).hash(hasher);
    session.hub_connected.hash(hasher);
    session.last_error.hash(hasher);
    session.send_now.hash(hasher);
    session.offers_steering().hash(hasher);
    session.can_steer().hash(hasher);
    session.messages.len().hash(hasher);
    let last_idx = session.messages.len().saturating_sub(1);
    for (idx, msg) in session.messages.iter().enumerate() {
        msg.id.hash(hasher);
        std::ptr::from_ref(Arc::as_ref(msg)).hash(hasher);
        std::mem::discriminant(&msg.role).hash(hasher);
        msg.is_streaming.hash(hasher);
        msg.text.len().hash(hasher);
        msg.thinking.len().hash(hasher);
        msg.tool_calls.len().hash(hasher);
        msg.checkpoint.is_some().hash(hasher);
        if idx == last_idx || msg.is_streaming {
            hash_tail_bytes(msg.text.as_bytes(), hasher);
            hash_tail_bytes(msg.thinking.as_bytes(), hasher);
            for tc in &msg.tool_calls {
                tc.call_id.hash(hasher);
                tc.name.hash(hasher);
                std::mem::discriminant(&tc.status).hash(hasher);
                tc.summary.len().hash(hasher);
                tc.output.as_deref().map_or(0, str::len).hash(hasher);
                if let Some(out) = tc.output.as_deref() {
                    hash_tail_bytes(out.as_bytes(), hasher);
                }
                tc.touched_files.len().hash(hasher);
            }
        }
        if let Some(plan) = &msg.plan {
            plan.request_id.hash(hasher);
            plan.tool_call_id.hash(hasher);
            std::mem::discriminant(&plan.decision).hash(hasher);
            plan.name.hash(hasher);
            plan.plan_markdown.len().hash(hasher);
        }
    }
    if let Some(perm) = &session.pending_permission {
        perm.request_id.hash(hasher);
        perm.title.hash(hasher);
    }
    if let Some(plan) = &session.pending_plan {
        plan.request_id.hash(hasher);
        plan.tool_call_id.hash(hasher);
        std::mem::discriminant(&plan.decision).hash(hasher);
        plan.plan_markdown.len().hash(hasher);
    }
    session.prompt_queue.len().hash(hasher);
    for item in session.prompt_queue.iter() {
        item.id.hash(hasher);
        item.text.hash(hasher);
    }
    session.scheduled_prompts.len().hash(hasher);
    for item in session.scheduled_prompts.iter() {
        item.id.hash(hasher);
        item.text.hash(hasher);
        item.send_at.hash(hasher);
        item.attachments.len().hash(hasher);
    }
    session.models.len().hash(hasher);
    session.config_options.len().hash(hasher);
    for opt in session.config_options.iter() {
        opt.id.hash(hasher);
        opt.current_value.hash(hasher);
    }
    session.usage.input_tokens.hash(hasher);
    session.usage.output_tokens.hash(hasher);
    for window in &session.usage.quota_windows {
        window.label.hash(hasher);
        window.used_percent.to_bits().hash(hasher);
        window.reset_at.hash(hasher);
    }
    session.usage.cached_input_tokens.hash(hasher);
    session.usage.context_used_tokens.hash(hasher);
    session.usage.context_window_tokens.hash(hasher);
    session.usage.total_tokens().hash(hasher);
    session
        .usage_limit_continue
        .as_ref()
        .map(|pending| pending.send_at)
        .hash(hasher);
    hash_background_remote_state(&session.background, now, hasher);
}

/// Hashes what the companion shows of background work: a task or subagent starting, changing, or ending, or
/// the wake-up changing or expiring. A task's output never reaches the hash.
fn hash_background_remote_state(
    work: &BackgroundWork,
    now: SystemTime,
    hasher: &mut DefaultHasher,
) {
    if work.is_empty() && !work.is_running() {
        0_u8.hash(hasher);
        return;
    }
    1_u8.hash(hasher);
    work.running_count().hash(hasher);
    work.tasks().len().hash(hasher);
    for task in work.tasks() {
        task.id.hash(hasher);
        std::mem::discriminant(&task.state).hash(hasher);
        task.can_stop.hash(hasher);
        task.kind.hash(hasher);
        task.name.hash(hasher);
        task.description.hash(hasher);
    }
    if let Some(wakeup) = work.wakeup(now) {
        wakeup.at.hash(hasher);
        wakeup.reason.hash(hasher);
    }
}

/// Hashes a bounded trailing slice so streaming fingerprint checks stay O(1) even for megabyte
/// messages and tool outputs.
fn hash_tail_bytes(bytes: &[u8], hasher: &mut DefaultHasher) {
    const TAIL_BYTES: usize = 64;
    let start = bytes.len().saturating_sub(TAIL_BYTES);
    bytes.get(start..).unwrap_or(bytes).hash(hasher);
}

/// Resolves a provider CLI binary path using cached CLI detection statuses with PATH fallback.
#[must_use]
pub fn resolve_provider_binary_from_cache(
    provider: ProviderId,
    profiles: &AgentProfilesConfig,
    cli_statuses: &BTreeMap<ProviderId, CliStatus>,
) -> Option<PathBuf> {
    let custom = profiles.custom_binaries.get(&provider).cloned();
    cli_statuses
        .get(&provider)
        .and_then(|s| s.binary_path.clone())
        .or_else(|| resolve_binary(provider, custom.as_deref()))
}

fn remote_provider_options(
    cwd: &Path,
    profiles: &AgentProfilesConfig,
    cli_statuses: &BTreeMap<ProviderId, CliStatus>,
) -> Vec<ProviderOptionDto> {
    ALL_PROVIDERS
        .iter()
        .copied()
        .filter(|&provider| profiles.is_provider_enabled(provider))
        .map(|provider| {
            // Read only the background-populated CLI cache so periodic snapshot ticks never run
            // synchronous filesystem PATH probes on the UI thread.
            let installed = cli_statuses
                .get(&provider)
                .and_then(|s| s.binary_path.as_ref())
                .is_some();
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
                    .preferred_model_for_workspace(cwd, provider)
                    .map(ToOwned::to_owned),
            }
        })
        .collect()
}

fn session_to_chat_detail(
    workspace_id: &str,
    st: &AgentSessionState,
    updated_at_secs: u64,
    approval: Option<ApprovalMode>,
    now: SystemTime,
) -> ChatDetailDto {
    let background_tasks = BackgroundTaskDto::from_work(&st.background);
    let summary = ChatSummaryDto {
        chat_id: st.chat_id.clone(),
        workspace_id: workspace_id.to_owned(),
        provider: st.provider,
        provider_label: st.provider.display_name().to_owned(),
        profile_label: st.profile_label.clone(),
        title: st.title.clone(),
        marked: st.marked,
        selected_model: st.selected_model.clone(),
        run_state: RemoteRunState::from(st.run_state),
        has_pending_permission: st.pending_permission.is_some(),
        has_pending_plan: st.pending_plan.is_some(),
        archived: false,
        message_count: st.messages.len(),
        updated_at_secs,
        last_error: st.last_error.as_ref().map(ChatError::text),
        background_task_count: st.background.running_count(),
        background_wakeup: BackgroundWakeupDto::from_work(&st.background, now),
        usage_limit_continue_at_secs: st
            .usage_limit_continue
            .as_ref()
            .and_then(PendingUsageLimitContinue::send_at_secs),
    };

    ChatDetailDto {
        summary,
        messages: st.messages.clone(),
        models: st.models.to_vec(),
        config_options: with_permission_option(
            st.provider,
            &st.config_options,
            approval.unwrap_or_default(),
            st.full_auto,
        ),
        pending_permission: st.pending_permission.clone(),
        pending_plan: st.pending_plan.clone(),
        queued_prompts: st.prompt_queue.iter().map(|q| q.text.clone()).collect(),
        queue_items: QueuedPromptDto::from_queue(&st.prompt_queue, st.send_now),
        scheduled_items: ScheduledPromptDto::from_queue(&st.scheduled_prompts),
        connecting_prompt_id: st.connecting_prompt().map(|prompt| prompt.id),
        offers_steering: st.offers_steering(),
        can_steer: st.can_steer(),
        background_tasks,
        supports_images: st.supports_images,
        approval_mode: approval,
        switch: None,
        usage: st.usage.clone(),
        usage_limits: UsageLimitDto::from_windows(&st.usage.quota_windows, unix_seconds(now)),
    }
}

fn archived_chat_snapshot(workspace_id: &str, stored: &ArchivedChat) -> ArchivedChatSnapshot {
    let summary = ChatSummaryDto {
        chat_id: stored.id.clone(),
        workspace_id: workspace_id.to_owned(),
        provider: stored.provider,
        provider_label: stored.provider.display_name().to_owned(),
        profile_label: stored.profile_label.clone(),
        title: stored.title.clone(),
        marked: false,
        selected_model: stored.model_id.clone(),
        run_state: RemoteRunState::Idle,
        has_pending_permission: false,
        has_pending_plan: false,
        archived: true,
        message_count: stored.message_count,
        updated_at_secs: stored.updated_at_secs,
        last_error: None,
        background_task_count: 0,
        background_wakeup: None,
        usage_limit_continue_at_secs: None,
    };

    ArchivedChatSnapshot {
        summary,
        transcript: stored.clone(),
    }
}

/// Orders active chats with the most recently updated / newest chats at the top for mobile lists.
/// Unsaved chats sort first. Creation order breaks timestamp ties, including older stores whose
/// active chats received the same timestamp during shutdown.
fn sort_active_chats_newest_first(mut indexed: Vec<(usize, ChatDetailDto)>) -> Vec<ChatDetailDto> {
    indexed.sort_by_cached_key(|(index, chat)| {
        Reverse((
            chat.summary.updated_at_secs == 0,
            chat.summary.updated_at_secs,
            WorkspaceChatStore::chat_creation_order(&chat.summary.chat_id),
            *index,
        ))
    });
    indexed.into_iter().map(|(_, chat)| chat).collect()
}

/// Extracts a short readable project name from a workspace root path.
#[must_use]
pub fn workspace_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map_or_else(|| path.display().to_string(), ToOwned::to_owned)
}

#[cfg(test)]
mod background_tests;

#[cfg(test)]
mod connecting_prompt_tests;

#[cfg(test)]
mod steering_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod permission_tests;
