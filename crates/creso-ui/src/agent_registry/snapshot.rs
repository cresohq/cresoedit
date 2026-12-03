//! Pure-Rust Remote Companion snapshot generation from [`WorkspaceAgentRuntime`].

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::{
    ALL_PROVIDERS, AgentProfilesConfig, AgentRunState, CliStatus, ProviderId, StoredChat,
    WorkspaceChatStore, resolve_binary,
};
use creso_remote::{
    ChatDetailDto, ChatSummaryDto, ProfileOptionDto, ProviderOptionDto, QueuedPromptDto,
    RemoteRunState, WorkspaceOverviewDto, WorkspaceSnapshot, git_dirty_count,
    git_overview_from_summary,
};

use super::runtime::WorkspaceAgentRuntime;
use crate::agent_panel::AgentSessionState;

/// Builds a complete remote-serializable snapshot for a single workspace runtime.
///
/// Prefers `live_git` (from an open desktop window) when present and falls back to the
/// runtime's cached headless Git overview. Reuses cached archived chat DTOs via [`Arc`]
/// whenever the workspace's archive fingerprint is unchanged.
#[must_use]
pub(crate) fn build_workspace_snapshot(
    runtime: &mut WorkspaceAgentRuntime,
    profiles: &AgentProfilesConfig,
    cli_statuses: &BTreeMap<ProviderId, CliStatus>,
    live_git: Option<&creso_git::RepoSummary>,
) -> WorkspaceSnapshot {
    let workspace_id = runtime.workspace_id.clone();
    let root_path = runtime.root_path.clone();
    let name = workspace_display_name(&root_path);

    let mut indexed_active: Vec<(usize, ChatDetailDto)> = Vec::new();
    let mut working_count = 0_usize;
    let mut approval_count = 0_usize;
    let mut error_count = 0_usize;

    for (idx, session) in runtime.visible_sessions(profiles).enumerate() {
        match session.run_state {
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
        let persisted_ts = runtime
            .chat_store
            .chats
            .iter()
            .find(|stored| stored.id == session.chat_id)
            .map_or(0, |stored| stored.updated_at_secs);
        indexed_active.push((
            idx,
            session_to_chat_detail(&workspace_id, session, persisted_ts),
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
        path: root_path.display().to_string(),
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
        stored.id.hash(&mut hasher);
        stored.provider.hash(&mut hasher);
        stored.profile_label.hash(&mut hasher);
        stored.title.hash(&mut hasher);
        stored.model_id.hash(&mut hasher);
        stored.updated_at_secs.hash(&mut hasher);
        stored.messages.len().hash(&mut hasher);
        if let Some(last) = stored.messages.last() {
            last.id.hash(&mut hasher);
            last.text.len().hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn cached_archived_chat_dtos(
    runtime: &mut WorkspaceAgentRuntime,
    profiles: &AgentProfilesConfig,
) -> Arc<Vec<ChatDetailDto>> {
    let fp = archived_chats_fingerprint(runtime, profiles);
    if let Some((cached_fp, cached)) = &runtime.archived_dto_cache
        && *cached_fp == fp
    {
        return Arc::clone(cached);
    }
    let workspace_id = &runtime.workspace_id;
    let built: Arc<Vec<ChatDetailDto>> = Arc::new(
        runtime
            .visible_archived_chats(profiles)
            .map(|stored| stored_chat_to_detail(workspace_id, stored))
            .collect(),
    );
    runtime.archived_dto_cache = Some((fp, Arc::clone(&built)));
    built
}

/// Zero-allocation fingerprint of a single workspace's Remote Companion state so periodic sync
/// ticks skip rebuilding and cloning snapshots whenever nothing changed.
pub(crate) fn hash_workspace_remote_state(
    runtime: &WorkspaceAgentRuntime,
    profiles: &AgentProfilesConfig,
    cli_statuses: &BTreeMap<ProviderId, CliStatus>,
    live_git: Option<&creso_git::RepoSummary>,
    hasher: &mut DefaultHasher,
) {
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
    for session in runtime.visible_sessions(profiles) {
        hash_session_remote_state(session, hasher);
    }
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

fn hash_session_remote_state(session: &AgentSessionState, hasher: &mut DefaultHasher) {
    session.chat_id.hash(hasher);
    session.provider.hash(hasher);
    session.profile_label.hash(hasher);
    session.title.hash(hasher);
    session.selected_model.hash(hasher);
    std::mem::discriminant(&session.run_state).hash(hasher);
    session.last_error.hash(hasher);
    session.send_now.hash(hasher);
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
    session.models.len().hash(hasher);
    session.config_options.len().hash(hasher);
    for opt in &session.config_options {
        opt.id.hash(hasher);
        opt.current_value.hash(hasher);
    }
    session.usage.input_tokens.hash(hasher);
    session.usage.output_tokens.hash(hasher);
    session.usage.cached_input_tokens.hash(hasher);
    session.usage.context_used_tokens.hash(hasher);
    session.usage.context_window_tokens.hash(hasher);
    session.usage.total_tokens().hash(hasher);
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
pub(crate) fn resolve_provider_binary_from_cache(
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
) -> ChatDetailDto {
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
        messages: st.messages.clone(),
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
        messages: stored.messages.clone(),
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
pub(crate) fn workspace_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map_or_else(|| path.display().to_string(), ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use creso_agents::{AgentProfilesConfig, ProviderId, UsageSnapshot};
    use creso_remote::{ChatDetailDto, ChatSummaryDto, GitOverviewDto, RemoteRunState};

    use super::{build_workspace_snapshot, sort_active_chats_newest_first, workspace_display_name};
    use crate::agent_registry::runtime::WorkspaceAgentRuntime;

    fn dummy_chat(id: &str, updated_at_secs: u64) -> ChatDetailDto {
        ChatDetailDto {
            summary: ChatSummaryDto {
                chat_id: id.to_owned(),
                workspace_id: String::from("ws-1"),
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

    #[test]
    fn active_chats_with_the_same_saved_time_keep_newest_creation_first() {
        let oldest = "codex-1700000000-20";
        let middle = "antigravity-1700000099-2";
        let newest = "codex-1700000099-10";
        let sorted = sort_active_chats_newest_first(vec![
            (0, dummy_chat(newest, 500)),
            (1, dummy_chat(middle, 500)),
            (2, dummy_chat(oldest, 500)),
        ]);
        let ids: Vec<_> = sorted
            .iter()
            .map(|chat| chat.summary.chat_id.as_str())
            .collect();
        assert_eq!(ids, vec![newest, middle, oldest]);
    }

    #[test]
    fn snapshot_reflects_headless_pinned_and_cached_git_state() {
        let mut rt = WorkspaceAgentRuntime::new(Path::new("/nonexistent/alpha"), true);
        rt.git_cache = Some(GitOverviewDto {
            is_repo: true,
            branch: String::from("main"),
            detached: false,
            upstream: Some(String::from("origin/main")),
            ahead: 0,
            behind: 0,
            in_merge: false,
            in_rebase: false,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
        });

        let profiles = AgentProfilesConfig::default();
        let cli_statuses = BTreeMap::new();
        let snap = build_workspace_snapshot(&mut rt, &profiles, &cli_statuses, None);
        let overview = snap.overview;
        assert!(overview.is_some());
        if let Some(ov) = overview {
            assert_eq!(ov.name, "alpha");
            assert!(!ov.window_open);
            assert!(ov.pinned);
            assert_eq!(ov.git_branch.as_deref(), Some("main"));
        }

        // Second snapshot reuses the exact same `Arc` allocation for archived chats.
        let snap2 = build_workspace_snapshot(&mut rt, &profiles, &cli_statuses, None);
        assert!(std::sync::Arc::ptr_eq(
            &snap.archived_chats,
            &snap2.archived_chats
        ));
    }

    #[test]
    fn remote_sync_fingerprint_is_stable_when_idle_and_changes_on_mutations() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;

        let fp = |rt: &WorkspaceAgentRuntime, profiles: &AgentProfilesConfig| {
            let mut h = DefaultHasher::new();
            super::hash_workspace_remote_state(rt, profiles, &BTreeMap::new(), None, &mut h);
            h.finish()
        };

        let mut rt = WorkspaceAgentRuntime::new(Path::new("/nonexistent/beta"), true);
        let profiles = AgentProfilesConfig::default();

        let idle_a = fp(&rt, &profiles);
        let idle_b = fp(&rt, &profiles);
        assert_eq!(idle_a, idle_b);

        rt.git_cache = Some(GitOverviewDto {
            is_repo: true,
            branch: String::from("feat/perf"),
            detached: false,
            upstream: None,
            ahead: 1,
            behind: 0,
            in_merge: false,
            in_rebase: false,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
        });
        let after_git = fp(&rt, &profiles);
        assert_ne!(idle_a, after_git);
    }

    #[test]
    fn snapshot_shares_arc_messages_and_fingerprint_tracks_streaming_tail() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;
        use std::sync::Arc;

        use creso_agents::ChatMessageRole;

        let cwd = Path::new("/nonexistent/gamma");
        let mut rt = WorkspaceAgentRuntime::new(cwd, true);
        let mut session = crate::agent_panel::AgentSessionState::new(
            1,
            String::from("codex-1"),
            cwd.to_path_buf(),
            ProviderId::Codex,
            None,
            None,
            String::from("#1"),
        );
        session.push_message(
            ChatMessageRole::Assistant,
            String::from("initial text"),
            Vec::new(),
            true,
        );
        rt.sessions.push(session);

        let profiles = AgentProfilesConfig::default();
        let snap = build_workspace_snapshot(&mut rt, &profiles, &BTreeMap::new(), None);
        let session_msg = rt
            .sessions
            .first()
            .and_then(|s| s.messages.first())
            .map(Arc::clone);
        let dto_msg = snap
            .active_chats
            .first()
            .and_then(|c| c.messages.first())
            .map(Arc::clone);
        assert!(
            matches!((session_msg, dto_msg), (Some(a), Some(b)) if Arc::ptr_eq(&a, &b)),
            "active chat snapshot should share Arc<ChatMessage> without deep cloning"
        );

        let fp = |rt: &WorkspaceAgentRuntime| {
            let mut h = DefaultHasher::new();
            super::hash_workspace_remote_state(rt, &profiles, &BTreeMap::new(), None, &mut h);
            h.finish()
        };
        let before = fp(&rt);
        if let Some(session) = rt.sessions.first_mut()
            && let Some(msg) = session.messages.last_mut()
        {
            Arc::make_mut(msg).text.push_str(" + streamed delta");
        }
        let after = fp(&rt);
        assert_ne!(before, after);
    }
}
