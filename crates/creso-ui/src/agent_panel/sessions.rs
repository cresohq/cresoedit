//! Window-facing session selection, creation, rename, archive, and workspace attachment.
//!
//! All underlying session state, `AgentHub` processes, and chat persistence live in
//! [`crate::agent_registry::AgentRegistry`].

use std::path::{Path, PathBuf};

use creso_agents::{LocalSessionId, ProviderId, clamp_chat_title};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{AppContext, Context, Focusable as _, Pixels, Point, Window};

use crate::actions::{ArchiveAgentChat, RenameAgentChat};
use crate::agent_registry::{AgentRegistry, normalize_workspace_path};
use crate::git_panel::AiCommitGenState;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// Selects an open agent tab in this window and pins its timeline to the bottom.
    pub(crate) fn select_agent_session(
        &self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(chat_id) = self
            .visible_agent_sessions(cx)
            .into_iter()
            .find(|s| s.local_id == local_id)
            .map(|s| s.chat_id.clone())
        else {
            return;
        };
        self.update_agent_state(cx, |agents| agents.active_chat_id = Some(chat_id.clone()));
        self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
        // Leave the PR / Pilot view of the fullscreen workspace so the chat is visible.
        self.agent_panel
            .update(cx, super::AgentPanelView::show_chat_stage);
        self.update_agent_state(cx, |agents| {
            agents.ui_for_chat_mut(&chat_id).pin_timeline_to_bottom();
        });
        self.refresh_active_chat_changed_files_stats(false, window, cx);
        AgentRegistry::park_idle_subprocesses(None, cx);
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// Connects a dormant persisted session to its CLI subprocess if not connected yet.
    /// Returns the (possibly updated) live `LocalSessionId`.
    pub(super) fn ensure_agent_session_connected(
        &self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) -> LocalSessionId {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::ensure_session_connected(&cwd, local_id, cx)
    }

    /// Binds this window to its active workspace inside [`AgentRegistry`].
    pub(crate) fn sync_workspace_chat_store(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let _ = window;
        let cwd = normalize_workspace_path(&self.active_agent_cwd());
        if self.agent_state(cx).attached_cwd.as_deref() == Some(cwd.as_path()) {
            return;
        }
        if let Some(previous_cwd) = self.update_agent_state(cx, |agents| agents.attached_cwd.take())
        {
            AgentRegistry::detach_window(&previous_cwd, self.window_id, cx);
            if self.git.ai_commit_gen.is_busy() {
                self.git.ai_commit_gen = AiCommitGenState::Idle;
                self.git.ai_commit_gen_repo = None;
            }
        }
        self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
        self.update_agent_state(cx, |agents| agents.active_chat_id = None);
        self.update_agent_state(cx, |agents| agents.attached_cwd = Some(cwd.clone()));
        AgentRegistry::attach_window(&cwd, self.window_id, self.agent_panel.downgrade(), cx);
        self.ensure_agent_ui_entries(cx);
    }

    /// Persists a live session into the global workspace chat store.
    pub(super) fn persist_live_session(
        &self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::persist_live_session(&cwd, local_id, cx);
    }

    /// Resolves which installed+enabled provider should generate commit messages.
    pub(crate) fn resolve_commit_message_provider(
        &self,
        cx: &Context<'_, Self>,
    ) -> Option<ProviderId> {
        let configured = ProviderId::parse(&self.config.commit_message_agent).filter(|provider| {
            self.agent_state(cx).profiles.is_provider_enabled(*provider)
                && self.is_cli_installed(*provider, cx)
        });
        if let Some(provider) = configured {
            return Some(provider);
        }

        let installed: Vec<ProviderId> = self
            .agent_state(cx)
            .profiles
            .enabled_providers()
            .filter(|provider| self.is_cli_installed(*provider, cx))
            .collect();
        if installed.len() == 1 {
            return installed.first().copied();
        }
        let preferred = self.agent_state(cx).profiles.default_provider;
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
        cx: &mut Context<'_, Self>,
    ) -> Option<LocalSessionId> {
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::spawn_ephemeral_session(&cwd, self.window_id, provider, prompt, cx) {
            Ok(local_id) => Some(local_id),
            Err(err) => {
                self.set_error(err);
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
        if !self.agent_state(cx).profiles.is_provider_enabled(provider) {
            return;
        }
        if self.resolve_provider_binary(provider, cx).is_none() {
            self.set_error(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
            ));
            self.open_agent_settings(window, cx);
            return;
        }

        let previous_active = self.active_agent_session_id(cx);
        let reuse_title = previous_active.and_then(|previous_id| {
            self.agent_session(previous_id, cx)
                .and_then(|s| s.is_unused().then(|| s.title.clone()))
        });
        let cwd = self.bound_agent_cwd(cx);

        match AgentRegistry::create_chat(&cwd, provider, None, None, None, reuse_title, cx) {
            Ok(created) => {
                self.update_agent_state(cx, |agents| {
                    agents.ui_for_chat_mut(&created.chat_id);
                });
                self.update_agent_state(cx, |agents| agents.active_chat_id = Some(created.chat_id));
                self.agent_panel
                    .update(cx, super::AgentPanelView::show_chat_stage);
                self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
                if !self.agent_fullscreen_open && !self.config.agent_dock_visible {
                    self.config.agent_dock_visible = true;
                    self.persist_config_async(cx);
                }
                if let Some(previous_id) = previous_active
                    && previous_id != created.local_id
                    && self
                        .agent_session(previous_id, cx)
                        .is_some_and(super::AgentSessionState::is_unused)
                {
                    self.archive_agent_session(previous_id, cx);
                }
                self.focus_agent_prompt_input(window, cx);
            }
            Err(err) => {
                self.set_error(err);
            }
        }
        cx.notify();
    }

    /// Opens the native context menu for an agent chat tab (Rename / Archive).
    pub(crate) fn open_agent_session_context_menu(
        &self,
        local_id: LocalSessionId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agent_session(local_id, cx).is_none() {
            return;
        }
        self.update_agent_state(cx, |agents| agents.context_menu_session = Some(local_id));
        self.select_agent_session(local_id, window, cx);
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
            .update_agent_state(cx, |agents| agents.context_menu_session.take())
            .or_else(|| self.active_agent_session_id(cx));
        let Some(local_id) = local_id else {
            return;
        };
        let Some(title) = self
            .agent_session(local_id, cx)
            .map(|session| session.title.clone())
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
        self.modal.active = Some(ActiveModal::RenameAgentChat {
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
        }) = &self.modal.active
        else {
            return;
        };
        let local_id = *local_id;
        let title = clamp_chat_title(&input.read(cx).value());
        if title.is_empty() {
            return;
        }

        let cwd = self.bound_agent_cwd(cx);
        if AgentRegistry::rename_chat(&cwd, local_id, &title, cx) {
            self.set_info("Chat renamed.");
        }
        self.dismiss_modal(window, cx);
        self.focus_agent_prompt_if_visible(window, cx);
        cx.notify();
    }

    /// Archives the chat targeted by the context menu (or the active chat).
    pub(crate) fn archive_context_menu_agent_chat(&mut self, cx: &mut Context<'_, Self>) {
        let local_id = self
            .update_agent_state(cx, |agents| agents.context_menu_session.take())
            .or_else(|| self.active_agent_session_id(cx));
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
        let archived_chat_id = self.agent_session(local_id, cx).map(|s| s.chat_id.clone());
        let cwd = self.bound_agent_cwd(cx);
        if let Some(title) = AgentRegistry::archive_session(&cwd, local_id, cx) {
            self.set_info(format!("Archived chat “{title}”."));
        }
        if let Some(chat_id) = archived_chat_id
            && self.agent_session(local_id, cx).is_none()
        {
            self.update_agent_state(cx, |agents| agents.ui_by_chat.remove(&chat_id));
            if self.agent_state(cx).active_chat_id.as_deref() == Some(chat_id.as_str()) {
                let next_chat = self
                    .visible_agent_sessions(cx)
                    .last()
                    .map(|s| s.chat_id.clone());
                self.update_agent_state(cx, |agents| agents.active_chat_id = next_chat);
            }
        }
        cx.notify();
    }

    /// Restores an archived workspace chat with its full saved messages and reconnects the CLI.
    pub(crate) fn restore_archived_chat(
        &self,
        chat_id: &str,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let target = cwd.clone();
        let workspace = cx.weak_entity();
        let handle = window.window_handle();
        AgentRegistry::restore_archived_chat(&cwd, chat_id, cx, move |result, cx| {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = workspace.update(cx, |this, cx| {
                        if this.bound_agent_cwd(cx) == target {
                            this.finish_restoring_archived_chat(result, window, cx);
                        }
                    });
                });
            });
        });
    }

    fn finish_restoring_archived_chat(
        &mut self,
        result: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match result {
            Ok(restored_chat_id) => {
                self.update_agent_state(cx, |agents| {
                    agents.ui_for_chat_mut(&restored_chat_id);
                });
                self.update_agent_state(cx, |agents| {
                    agents.active_chat_id = Some(restored_chat_id);
                });
                self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
                if !self.agent_fullscreen_open && !self.config.agent_dock_visible {
                    self.config.agent_dock_visible = true;
                    self.persist_config_async(cx);
                }
                self.focus_agent_prompt_input(window, cx);
            }
            Err(err) => {
                self.set_error(err.clone());
                if err.contains("CLI is not installed") {
                    self.open_agent_settings(window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Permanently deletes an archived chat from the workspace store.
    pub(crate) fn delete_archived_chat(&mut self, chat_id: &str, cx: &mut Context<'_, Self>) {
        let cwd = self.bound_agent_cwd(cx);
        if AgentRegistry::delete_archived_chat(&cwd, chat_id, cx) {
            self.set_info("Deleted archived chat.");
        }
        cx.notify();
    }

    pub(crate) fn delete_archived_chats(
        &mut self,
        chat_ids: &[String],
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::delete_archived_chats(&cwd, chat_ids, cx) {
            0 => {}
            1 => self.set_info("Deleted 1 archived chat."),
            n => self.set_info(format!("Deleted {n} archived chats.")),
        }
        cx.notify();
    }

    pub(super) fn active_agent_cwd(&self) -> PathBuf {
        self.explorer
            .tree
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
