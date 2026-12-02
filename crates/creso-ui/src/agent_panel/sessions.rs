//! Session lifecycle, workspace chat persistence, and the archive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use creso_agents::{
    AgentRunState, ApprovalMode, LocalSessionId, ProviderId, SessionLaunchSpec, StoredChat,
    WorkspaceChatStore, clamp_chat_title, oneshot_low_effort_config,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{AppContext, Context, Focusable as _, Pixels, Point, Window};
use tracing::{info, warn};

use super::{AgentPanelState, AgentSessionUi};
use crate::actions::{ArchiveAgentChat, RenameAgentChat};
use crate::git_panel::AiCommitGenState;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

impl AgentPanelState {
    pub(super) fn visible_archived_chats(&self) -> impl Iterator<Item = &StoredChat> {
        self.chat_store
            .archived_chats()
            .into_iter()
            .filter(|chat| self.profiles.is_provider_enabled(chat.provider))
    }

    pub(super) fn alloc_chat_id(&mut self, provider: ProviderId) -> String {
        let seq = self.chat_seq;
        self.chat_seq = self.chat_seq.saturating_add(1);
        WorkspaceChatStore::next_chat_id(provider, seq)
    }

    const fn alloc_dormant_id(&mut self) -> LocalSessionId {
        let id = self.dormant_seq;
        self.dormant_seq = self.dormant_seq.saturating_add(1);
        id
    }
}

impl CresoWorkspace {
    /// Selects an open agent tab and lazily reconnects it if hydrated from workspace storage.
    pub(crate) fn select_agent_session(
        &mut self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self
            .agents
            .visible_sessions()
            .any(|session| session.state.local_id == local_id)
        {
            return;
        }
        self.agents.active_session = Some(local_id);
        self.agents.show_archive_drawer = false;
        if let Some(session) = self.agents.session_mut(local_id) {
            session.pin_timeline_to_bottom();
        }
        // Viewing a tab must not keep or spawn a CLI; send / rewind / option picker connect lazily.
        self.park_idle_agent_subprocesses(None);
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// Stops idle agent CLI subprocesses while keeping chat tabs and message history in memory.
    ///
    /// Each Cursor/Codex agent (plus MCP children) can cost hundreds of MiB. Leaving every open
    /// tab connected therefore balloons process-tree RAM even when the user is only editing.
    pub(crate) fn park_idle_agent_subprocesses(&mut self, except: Option<LocalSessionId>) {
        let parkable: Vec<LocalSessionId> = self
            .agents
            .sessions
            .iter()
            .filter(|session| {
                except != Some(session.state.local_id)
                    && !session.rewinding
                    && session.state.can_park_subprocess()
            })
            .map(|session| session.state.local_id)
            .collect();
        for local_id in parkable {
            self.park_agent_subprocess(local_id);
        }
    }

    /// Terminates one session's hub subprocess and marks its UI tab dormant for later reconnect.
    pub(crate) fn park_agent_subprocess(&mut self, local_id: LocalSessionId) {
        let can_park = self
            .agents
            .session(local_id)
            .is_some_and(|session| !session.rewinding && session.state.can_park_subprocess());
        if !can_park {
            return;
        }
        self.agents.hub.close_session(local_id);
        if let Some(session) = self.agents.session_mut(local_id) {
            session.state.mark_parked();
        }
        info!(local_id, "Parked idle agent subprocess");
    }

    /// Connects a dormant persisted session to its CLI subprocess if not connected yet.
    /// Returns the (possibly updated) live `LocalSessionId`.
    pub(super) fn ensure_agent_session_connected(
        &mut self,
        local_id: LocalSessionId,
        cx: &Context<'_, Self>,
    ) -> LocalSessionId {
        // Keep at most one warm CLI (plus any still-busy parallel turns).
        self.park_idle_agent_subprocesses(Some(local_id));

        let Some(idx) = self
            .agents
            .sessions
            .iter()
            .position(|s| s.state.local_id == local_id)
        else {
            return local_id;
        };
        let Some(session) = self.agents.sessions.get(idx) else {
            return local_id;
        };
        if session.state.hub_connected
            || !self
                .agents
                .profiles
                .is_provider_enabled(session.state.provider)
        {
            return local_id;
        }
        let provider = session.state.provider;
        let profile_id = session.state.profile_id.clone();
        let cwd = session.state.cwd.clone();
        let resume_remote_id = session.state.remote_session_id.clone();
        let initial_model = session.state.selected_model.clone();
        let initial_config = session.state.thought_config_overrides();

        let Some(binary) = self.resolve_provider_binary(provider) else {
            if let Some(s) = self.agents.sessions.get_mut(idx) {
                s.state.last_error = Some(format!(
                    "{} CLI is not installed yet — install it in Settings → Agents.",
                    provider.display_name()
                ));
                s.state.run_state = AgentRunState::Error;
            }
            return local_id;
        };

        let profile = profile_id
            .as_deref()
            .and_then(|id| self.agents.profiles.profile_by_id(id))
            .or_else(|| self.agents.profiles.active_profile(provider))
            .cloned();
        let approval_mode = self.agents.profiles.approval_mode_for_workspace(&cwd);
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd,
            resume_remote_id,
            initial_model,
            initial_config,
            approval_mode,
            codex_network_access: self.agents.profiles.codex_network_access,
            oneshot_text: false,
        };
        match self.agents.hub.spawn_session(spec) {
            Ok(live_id) => {
                if let Some(s) = self.agents.sessions.get_mut(idx) {
                    s.state.local_id = live_id;
                    s.state.apply_profile(profile.as_ref());
                    s.state.hub_connected = true;
                    s.state.supports_images = None;
                    s.state.run_state = AgentRunState::Connecting;
                    s.state.turn_started_at = Some(Instant::now());
                    s.state.last_error = None;
                }
                if self.agents.active_session == Some(local_id) {
                    self.agents.active_session = Some(live_id);
                }
                self.ensure_working_timer_running(cx);
                live_id
            }
            Err(err) => {
                if let Some(s) = self.agents.sessions.get_mut(idx) {
                    s.state.last_error = Some(format!("Failed to reconnect session: {err}"));
                    s.state.run_state = AgentRunState::Error;
                }
                local_id
            }
        }
    }

    /// Loads the per-workspace chat store whenever the active project root changes and restores
    /// previously active (non-archived) chats so closing/reopening a window never loses them.
    pub(crate) fn sync_workspace_chat_store(&mut self, window: &Window, cx: &Context<'_, Self>) {
        let cwd = self.active_agent_cwd();
        if self.agents.loaded_store_cwd.as_deref() == Some(cwd.as_path()) {
            return;
        }
        if let Some(previous_cwd) = self.agents.loaded_store_cwd.clone() {
            // Keep project chats strictly isolated: flush + drop the previous workspace's
            // live tabs before swapping the in-memory store.
            self.unload_workspace_agent_sessions(&previous_cwd);
        }
        self.agents.show_archive_drawer = false;
        self.agents.loaded_store_cwd = Some(cwd.clone());
        cx.spawn_in(window, async move |weak, cx| {
            let load_cwd = cwd.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move { WorkspaceChatStore::load_for_workspace(&load_cwd) })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                if this.agents.loaded_store_cwd.as_deref() != Some(cwd.as_path()) {
                    return;
                }
                this.agents.chat_store = loaded;
                this.reconcile_live_chat_titles(&cwd, cx);
                this.hydrate_active_workspace_chats(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Persists then removes every live agent tab belonging to `cwd` so a project switch cannot
    /// leave the previous workspace's conversation selected or mix chats into another store.
    fn unload_workspace_agent_sessions(&mut self, cwd: &Path) {
        self.flush_agent_sessions_for_cwd(cwd);
        let to_close: Vec<LocalSessionId> = self
            .agents
            .sessions
            .iter()
            .filter(|session| session.state.cwd.as_path() == cwd)
            .map(|session| session.state.local_id)
            .collect();
        for local_id in to_close {
            self.agents.hub.close_session(local_id);
            if self.ai_commit_gen.session_id() == Some(local_id) {
                self.ai_commit_gen = AiCommitGenState::Idle;
            }
        }
        self.agents
            .sessions
            .retain(|session| session.state.cwd.as_path() != cwd);
        if self
            .agents
            .active_session
            .is_some_and(|id| self.agents.session(id).is_none())
        {
            self.agents.active_session = None;
        }
    }

    fn reconcile_live_chat_titles(&mut self, cwd: &Path, cx: &Context<'_, Self>) {
        let store = &mut self.agents.chat_store;
        let mut changed = false;
        for session in self
            .agents
            .sessions
            .iter_mut()
            .filter(|s| s.state.cwd == cwd)
        {
            let has_title = !session.state.title.starts_with('#');
            if let Some(stored) = store
                .chats
                .iter_mut()
                .find(|chat| chat.id == session.state.chat_id)
            {
                if has_title && stored.title != session.state.title {
                    stored.title.clone_from(&session.state.title);
                    changed = true;
                }
                if session.state.title_locked && !stored.title_locked {
                    stored.title_locked = true;
                    changed = true;
                } else if !session.state.title_locked {
                    session.state.title_locked = stored.title_locked;
                }
                session.state.title.clone_from(&stored.title);
            } else {
                if !has_title {
                    session.state.title = store.next_chat_title();
                }
                if !session.state.ephemeral && !session.state.messages.is_empty() {
                    store.upsert(session.state.to_stored_chat(false));
                    changed = true;
                }
            }
        }
        if changed {
            self.persist_workspace_chat_store_async(cx);
        }
    }

    fn hydrate_active_workspace_chats(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let stored_active: Vec<StoredChat> = self
            .agents
            .chat_store
            .active_chats()
            .into_iter()
            .cloned()
            .collect();
        for chat in stored_active.into_iter().rev() {
            if self
                .agents
                .sessions
                .iter()
                .any(|s| s.state.chat_id == chat.id)
            {
                continue;
            }
            let dormant_id = self.agents.alloc_dormant_id();
            let ui = AgentSessionUi::from_stored(dormant_id, chat, false);
            self.agents.sessions.push(ui);
        }
        let cwd = self.active_agent_cwd();
        let visible_ids: Vec<LocalSessionId> = self
            .agents
            .visible_sessions()
            .filter(|session| session.state.cwd.as_path() == cwd.as_path())
            .map(|session| session.state.local_id)
            .collect();
        self.agents.active_session =
            active_session_after_workspace_switch(self.agents.active_session, &visible_ids);
        if self.config.agent_dock_visible || self.agents.fullscreen_open {
            // Restore chat tabs without keeping CLIs warm until the user actually prompts.
            self.park_idle_agent_subprocesses(None);
            self.focus_agent_prompt_if_visible(window, cx);
        }
    }

    pub(super) fn persist_workspace_chat_store_async(&mut self, cx: &Context<'_, Self>) {
        let cwd = self
            .agents
            .loaded_store_cwd
            .clone()
            .unwrap_or_else(|| self.active_agent_cwd());
        let snapshot = self.agents.chat_store.clone();
        self.agents.chat_save_revision += 1;
        let revision = self.agents.chat_save_revision;
        let saved_revisions = Arc::clone(&self.agents.saved_chat_revisions);
        cx.background_executor()
            .spawn(async move {
                save_chat_snapshot(&snapshot, &cwd, revision, &saved_revisions);
            })
            .detach();
    }

    pub(super) fn persist_live_session(
        &mut self,
        local_id: LocalSessionId,
        cx: &Context<'_, Self>,
    ) {
        let Some(session) = self.agents.session(local_id) else {
            return;
        };
        if session.state.ephemeral || session.state.messages.is_empty() {
            return;
        }
        // Never mix another project's chat into the currently loaded workspace store.
        if self
            .agents
            .loaded_store_cwd
            .as_ref()
            .is_some_and(|cwd| session.state.cwd.as_path() != cwd.as_path())
        {
            return;
        }
        let stored = session.state.to_stored_chat(false);
        self.agents.chat_store.upsert(stored);
        self.persist_workspace_chat_store_async(cx);
    }

    /// Closes a hidden one-shot session without archiving it into the chat store.
    pub(crate) fn discard_ephemeral_session(
        &mut self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) {
        self.agents.hub.close_session(local_id);
        self.agents
            .sessions
            .retain(|s| s.state.local_id != local_id);
        if self.agents.active_session == Some(local_id) {
            let next_visible = self
                .agents
                .visible_sessions()
                .next()
                .map(|s| s.state.local_id);
            self.agents.active_session = next_visible;
        }
        if self.ai_commit_gen.session_id() == Some(local_id) {
            self.ai_commit_gen = AiCommitGenState::Idle;
        }
        cx.notify();
    }

    /// Resolves which installed+enabled provider should generate commit messages.
    pub(crate) fn resolve_commit_message_provider(&self) -> Option<ProviderId> {
        let configured = ProviderId::parse(&self.config.commit_message_agent).filter(|provider| {
            self.agents.profiles.is_provider_enabled(*provider)
                && self.agents.is_cli_installed(*provider)
        });
        if let Some(provider) = configured {
            return Some(provider);
        }

        let installed: Vec<ProviderId> = self
            .agents
            .profiles
            .enabled_providers()
            .filter(|provider| self.agents.is_cli_installed(*provider))
            .collect();
        if installed.len() == 1 {
            return installed.first().copied();
        }
        let preferred = self.agents.profiles.default_provider;
        if installed.contains(&preferred) {
            return Some(preferred);
        }
        installed.first().copied()
    }

    /// Spawns a dock-hidden session for background tasks (AI commit message).
    pub(crate) fn spawn_ephemeral_agent_session(
        &mut self,
        provider: ProviderId,
        prompt: String,
        cx: &Context<'_, Self>,
    ) -> Option<LocalSessionId> {
        if !self.agents.profiles.is_provider_enabled(provider) {
            self.set_error(format!(
                "{} is disabled — enable it in Settings → Agents.",
                provider.display_name()
            ));
            return None;
        }
        let Some(binary) = self.resolve_provider_binary(provider) else {
            self.set_error(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
            ));
            return None;
        };

        let profile = self.agents.profiles.active_profile(provider).cloned();
        // Oneshot commit turns skip the preferred coding model/effort — protocol
        // init picks a fast model and forces low effort via `oneshot_text`.
        let initial_config = oneshot_low_effort_config(std::collections::BTreeMap::new());
        let cwd = self.active_agent_cwd();
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: cwd.clone(),
            resume_remote_id: None,
            initial_model: None,
            initial_config,
            // Commit-message turns should not block on approval prompts.
            approval_mode: ApprovalMode::AutoApprove,
            codex_network_access: false,
            oneshot_text: true,
        };

        match self.agents.hub.spawn_session(spec) {
            Ok(local_id) => {
                let chat_id = self.agents.alloc_chat_id(provider);
                let mut ui = AgentSessionUi::new(
                    local_id,
                    chat_id,
                    cwd,
                    provider,
                    profile.as_ref(),
                    None,
                    String::from("Commit message"),
                );
                ui.state.ephemeral = true;
                ui.state.prompt_queue.enqueue(prompt, Vec::new());
                self.agents.sessions.push(ui);
                self.ensure_working_timer_running(cx);
                info!(local_id, provider = %provider, "Spawned ephemeral agent session");
                Some(local_id)
            }
            Err(err) => {
                self.set_error(format!(
                    "Failed to start {}: {err}",
                    provider.display_name()
                ));
                None
            }
        }
    }

    /// Spawns a fresh concurrent agent session for `provider` scoped to this workspace.
    ///
    /// If the previously active session is still unused (empty chat), it is discarded so a
    /// misclick on the wrong provider does not leave a dead tab behind.
    pub(crate) fn spawn_agent_session(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.agents.profiles.is_provider_enabled(provider) {
            return;
        }
        let Some(binary) = self.resolve_provider_binary(provider) else {
            self.set_error(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
            ));
            self.open_agent_settings(window, cx);
            return;
        };

        let previous_active = self.agents.active_session;
        let profile = self.agents.profiles.active_profile(provider).cloned();
        let cwd = self.active_agent_cwd();
        let initial_model = self
            .agents
            .profiles
            .preferred_model_for_workspace(&cwd, provider)
            .map(ToOwned::to_owned);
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
                // Reuse the title when replacing an unused empty tab so Cursor↔Codex
                // misclicks do not burn chat numbers.
                let reuse_title = previous_active.and_then(|previous_id| {
                    self.agents.session(previous_id).and_then(|session| {
                        session
                            .state
                            .is_unused()
                            .then(|| session.state.title.clone())
                    })
                });
                let title = reuse_title.unwrap_or_else(|| self.agents.chat_store.next_chat_title());
                let ui = AgentSessionUi::new(
                    local_id,
                    chat_id,
                    cwd,
                    provider,
                    profile.as_ref(),
                    initial_model,
                    title,
                );
                self.agents.sessions.push(ui);
                self.agents.active_session = Some(local_id);
                self.agents.show_archive_drawer = false;
                if !self.agents.fullscreen_open && !self.config.agent_dock_visible {
                    self.config.agent_dock_visible = true;
                    self.persist_config_async(cx);
                }
                if let Some(previous_id) = previous_active
                    && previous_id != local_id
                    && self
                        .agents
                        .session(previous_id)
                        .is_some_and(|session| session.state.is_unused())
                {
                    self.archive_agent_session(previous_id, cx);
                }
                self.focus_agent_prompt_input(window, cx);
                self.ensure_working_timer_running(cx);
                info!(local_id, provider = %provider, "Spawned parallel agent session");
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

    /// Opens the native context menu for an agent chat tab (Rename / Archive).
    pub(crate) fn open_agent_session_context_menu(
        &mut self,
        local_id: LocalSessionId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agents.session(local_id).is_none() {
            return;
        }
        self.agents.context_menu_session = Some(local_id);
        self.select_agent_session(local_id, window, cx);
        // NativeMenu dispatches via the focused handle — keep workspace focus so actions fire.
        self.focus_handle(cx).focus(window, cx);
        NativeMenu::new()
            .menu("Rename Chat", Box::new(RenameAgentChat))
            .separator()
            .menu("Archive Chat", Box::new(ArchiveAgentChat))
            .show(position, window, cx);
    }

    /// Opens the rename modal for the chat targeted by the context menu (or the active chat).
    pub(crate) fn begin_rename_agent_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let local_id = self
            .agents
            .context_menu_session
            .take()
            .or(self.agents.active_session);
        let Some(local_id) = local_id else {
            return;
        };
        let Some(title) = self
            .agents
            .session(local_id)
            .map(|session| session.state.title.clone())
        else {
            return;
        };

        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Chat name"));
        input.update(cx, |state, cx| {
            state.set_value(title.as_str(), window, cx);
            let len = state.value().len();
            if len > 0 {
                state.set_selected_range(0..len, cx);
            }
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit_rename_agent_chat(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {}
            },
        );

        self.cancel_theme_preview(window, cx);
        input.update(cx, |state, cx| state.focus(window, cx));
        self.active_modal = Some(ActiveModal::RenameAgentChat {
            local_id,
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// Applies the rename modal value to the live session and workspace chat store.
    pub(crate) fn submit_rename_agent_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(ActiveModal::RenameAgentChat {
            local_id, input, ..
        }) = &self.active_modal
        else {
            return;
        };
        let local_id = *local_id;
        let title = clamp_chat_title(&input.read(cx).value());
        if title.is_empty() {
            return;
        }

        let (chat_id, ephemeral, has_messages) = {
            let Some(session) = self.agents.session_mut(local_id) else {
                self.dismiss_modal(window, cx);
                return;
            };
            session.state.title.clone_from(&title);
            session.state.title_locked = true;
            (
                session.state.chat_id.clone(),
                session.state.ephemeral,
                !session.state.messages.is_empty(),
            )
        };
        let already_stored = self
            .agents
            .chat_store
            .chats
            .iter()
            .any(|chat| chat.id == chat_id);

        if !ephemeral && (has_messages || already_stored) {
            if !self.agents.chat_store.rename(&chat_id, &title)
                && let Some(stored) = self
                    .agents
                    .session(local_id)
                    .map(|session| session.state.to_stored_chat(false))
            {
                self.agents.chat_store.upsert(stored);
            }
            self.persist_workspace_chat_store_async(cx);
        }

        self.set_info("Chat renamed.");
        self.dismiss_modal(window, cx);
        self.focus_agent_prompt_if_visible(window, cx);
        cx.notify();
    }

    /// Archives the chat targeted by the context menu (or the active chat).
    pub(crate) fn archive_context_menu_agent_chat(&mut self, cx: &mut Context<'_, Self>) {
        let local_id = self
            .agents
            .context_menu_session
            .take()
            .or(self.agents.active_session);
        if let Some(local_id) = local_id {
            self.archive_agent_session(local_id, cx);
        }
    }

    /// Archives an active agent chat (persists its full conversation to the workspace archive,
    /// stops its background subprocess, and removes it from active tabs).
    pub(crate) fn archive_agent_session(
        &mut self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .agents
            .session(local_id)
            .is_some_and(|session| session.rewinding)
        {
            return;
        }
        if let Some(session) = self.agents.session(local_id) {
            let stored = session.state.to_stored_chat(true);
            let title = stored.title.clone();
            if !stored.messages.is_empty() {
                self.agents.chat_store.upsert(stored);
                self.persist_workspace_chat_store_async(cx);
                self.set_info(format!("Archived chat “{title}”."));
            }
        }
        self.agents.hub.close_session(local_id);
        self.agents
            .sessions
            .retain(|s| s.state.local_id != local_id);
        if self.agents.active_session == Some(local_id) {
            let last_visible = self
                .agents
                .visible_sessions()
                .next_back()
                .map(|s| s.state.local_id);
            self.agents.active_session = last_visible;
        }
        cx.notify();
    }

    /// Restores an archived workspace chat with its full saved messages and reconnects the CLI.
    pub(crate) fn restore_archived_chat(
        &mut self,
        chat_id: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self
            .agents
            .visible_archived_chats()
            .any(|chat| chat.id == chat_id)
        {
            return;
        }
        let Some(stored) = self.agents.chat_store.unarchive(chat_id) else {
            return;
        };
        let provider = stored.provider;
        let Some(binary) = self.resolve_provider_binary(provider) else {
            self.agents.chat_store.archive(chat_id);
            self.set_error(format!(
                "{} CLI is not installed yet.",
                provider.display_name()
            ));
            self.open_agent_settings(window, cx);
            return;
        };

        let profile = stored
            .profile_id
            .as_deref()
            .and_then(|id| self.agents.profiles.profile_by_id(id))
            .or_else(|| self.agents.profiles.active_profile(provider))
            .cloned();
        let approval_mode = self
            .agents
            .profiles
            .approval_mode_for_workspace(&stored.cwd);
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: stored.cwd.clone(),
            resume_remote_id: stored
                .remote_session_id
                .clone()
                .filter(|id| !id.trim().is_empty() && id != "default" && id != "default-thread"),
            initial_model: stored.model_id.clone(),
            // Archived chats do not store effort yet — use the workspace's last preference.
            initial_config: self
                .agents
                .profiles
                .preferred_config_for_workspace(&stored.cwd, provider),
            approval_mode,
            codex_network_access: self.agents.profiles.codex_network_access,
            oneshot_text: false,
        };

        match self.agents.hub.spawn_session(spec) {
            Ok(local_id) => {
                let mut ui = AgentSessionUi::from_stored(local_id, stored, true);
                ui.state.apply_profile(profile.as_ref());
                self.agents.sessions.push(ui);
                self.agents.active_session = Some(local_id);
                self.agents.show_archive_drawer = false;
                self.persist_workspace_chat_store_async(cx);
                if !self.agents.fullscreen_open && !self.config.agent_dock_visible {
                    self.config.agent_dock_visible = true;
                    self.persist_config_async(cx);
                }
                self.focus_agent_prompt_input(window, cx);
                self.ensure_working_timer_running(cx);
            }
            Err(err) => {
                self.agents.chat_store.archive(chat_id);
                self.set_error(format!("Failed to resume archived chat: {err}"));
            }
        }
        cx.notify();
    }

    /// Permanently deletes an archived chat from the workspace store.
    pub(crate) fn delete_archived_chat(&mut self, chat_id: &str, cx: &mut Context<'_, Self>) {
        if self.agents.chat_store.delete_permanently(chat_id) {
            self.persist_workspace_chat_store_async(cx);
            self.set_info("Deleted archived chat.");
        }
        cx.notify();
    }

    /// Synchronously flushes all active workspace chats to disk so window close or `⌘Q` never loses them.
    pub(crate) fn flush_live_agent_sessions_sync(&mut self) {
        let cwd = self
            .agents
            .loaded_store_cwd
            .clone()
            .unwrap_or_else(|| self.active_agent_cwd());
        self.flush_agent_sessions_for_cwd(&cwd);
    }

    fn flush_agent_sessions_for_cwd(&mut self, cwd: &Path) {
        let mut dirty = false;
        for session in &self.agents.sessions {
            if session.state.ephemeral || session.state.cwd.as_path() != cwd {
                continue;
            }
            let stored = session.state.to_stored_chat(false);
            if !stored.messages.is_empty() {
                self.agents.chat_store.upsert(stored);
                dirty = true;
            }
        }
        if dirty {
            self.agents.chat_save_revision += 1;
            save_chat_snapshot(
                &self.agents.chat_store,
                cwd,
                self.agents.chat_save_revision,
                &self.agents.saved_chat_revisions,
            );
        }
    }

    pub(super) fn active_agent_cwd(&self) -> PathBuf {
        self.project_tree
            .as_ref()
            .map(|idx| idx.root_path.clone())
            .or_else(|| {
                self.active_focused_document()
                    .and_then(creso_core::Document::path)
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

fn save_chat_snapshot(
    snapshot: &WorkspaceChatStore,
    cwd: &Path,
    revision: u64,
    saved_revisions: &Mutex<HashMap<PathBuf, u64>>,
) {
    // A title update and a turn completion can queue snapshots in quick succession.
    let Ok(mut saved_revisions) = saved_revisions.lock() else {
        warn!("Workspace agent chat save lock is poisoned");
        return;
    };
    let saved = saved_revisions.entry(cwd.to_path_buf()).or_default();
    if revision > *saved {
        match snapshot.save_for_workspace(cwd) {
            Ok(()) => *saved = revision,
            Err(err) => {
                // Logged here; callers that can reach the workspace surface this via status.
                warn!(
                    error = %err,
                    message = %crate::user_error::user_message(
                        crate::user_error::ErrorDomain::Agent,
                        format!("could not save chat ({err})")
                    ),
                    "Failed to persist workspace agent chat store"
                );
            }
        }
    }
}

/// Dock/fullscreen tabs are scoped to the currently loaded workspace chat store.
pub(super) fn is_visible_workspace_session(
    ephemeral: bool,
    provider_enabled: bool,
    session_cwd: &Path,
    loaded_store_cwd: Option<&Path>,
) -> bool {
    !ephemeral && provider_enabled && loaded_store_cwd.is_none_or(|cwd| session_cwd == cwd)
}

/// Keeps the prior selection only when it still belongs to the newly loaded workspace.
pub(super) fn active_session_after_workspace_switch(
    current_active: Option<LocalSessionId>,
    visible_for_workspace: &[LocalSessionId],
) -> Option<LocalSessionId> {
    if current_active.is_some_and(|id| visible_for_workspace.contains(&id)) {
        return current_active;
    }
    visible_for_workspace.last().copied()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{active_session_after_workspace_switch, is_visible_workspace_session};

    #[test]
    fn visible_sessions_require_loaded_workspace_match() {
        let project_a = PathBuf::from("/tmp/project-a");
        let project_b = PathBuf::from("/tmp/project-b");
        assert!(is_visible_workspace_session(
            false,
            true,
            project_a.as_path(),
            Some(project_a.as_path())
        ));
        assert!(!is_visible_workspace_session(
            false,
            true,
            project_a.as_path(),
            Some(project_b.as_path())
        ));
        assert!(!is_visible_workspace_session(
            true,
            true,
            project_a.as_path(),
            Some(project_a.as_path())
        ));
        assert!(!is_visible_workspace_session(
            false,
            false,
            project_a.as_path(),
            Some(project_a.as_path())
        ));
        assert!(is_visible_workspace_session(
            false,
            true,
            project_a.as_path(),
            None
        ));
    }

    #[test]
    fn workspace_switch_clears_foreign_active_chat() {
        assert_eq!(
            active_session_after_workspace_switch(Some(7), &[1, 2]),
            Some(2)
        );
        assert_eq!(
            active_session_after_workspace_switch(Some(2), &[1, 2]),
            Some(2)
        );
        assert_eq!(active_session_after_workspace_switch(Some(9), &[]), None);
        assert_eq!(active_session_after_workspace_switch(None, &[3]), Some(3));
    }

    #[test]
    fn path_compare_helper_uses_exact_workspace_roots() {
        let left: &Path = Path::new("/repo/a");
        let right = PathBuf::from("/repo/b");
        assert!(!is_visible_workspace_session(
            false,
            true,
            left,
            Some(right.as_path())
        ));
    }
}
