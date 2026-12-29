//! Window-facing session selection, creation, rename, archive, and workspace attachment.
//!
//! All underlying session state, `AgentHub` processes, and chat persistence live in
//! [`creso_chats::agent_registry::AgentRegistry`].

use creso_ui_agents::editor::{self, AppChats as _, with_app};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::{Path, PathBuf};

use creso_agents::{LocalSessionId, ProviderId, clamp_chat_title};
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{App, AppContext, ClickEvent, Pixels, Point, Window};

use crate::{Chat, ChatContext};
use creso_chats::agent_registry::{
    AgentRegistry, ChatStart, EphemeralRequest, normalize_workspace_path,
};
use creso_chats::words::ChatError;
use creso_ui_shared::actions::{ArchiveAgentChat, RenameAgentChat, ToggleAgentChatMark};

impl Chat {
    /// Selects an agent chat and shows it in the AI workspace.
    pub fn show_agent_chat(
        &self,
        chat_id: &str,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let mut chats = self.visible_agent_sessions(cx).into_iter();
        let chat = chats.find(|chat| chat.chat_id == chat_id);
        if let Some(local_id) = chat.map(|chat| chat.local_id) {
            self.show_session(local_id, window, cx);
        }
    }

    /// Shows an open chat in the fullscreen workspace.
    fn show_session(
        &self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        self.panel()
            .update(cx, super::AgentPanelView::show_chat_stage);
        self.select_agent_session(local_id, window, cx);
    }

    /// Selects an open agent tab in this window and pins its timeline to the bottom.
    pub(crate) fn select_agent_session(
        &self,
        local_id: LocalSessionId,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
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
        self.panel()
            .update(cx, super::AgentPanelView::close_archive_preview);
        // Leave the PR / Pilot view of the fullscreen workspace so the chat is visible.
        self.panel()
            .update(cx, super::AgentPanelView::show_chat_stage);
        self.update_agent_state(cx, |agents| {
            agents.ui_for_chat_mut(&chat_id).pin_timeline_to_bottom();
        });
        self.refresh_active_chat_changed_files_stats(false, window, cx);
        AgentRegistry::park_idle_subprocesses(None, &mut cx.chats());
        AgentRegistry::ensure_usage_probed(local_id, &cx.chats_ref());
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// Connects a dormant persisted session to its CLI subprocess if not connected yet.
    /// Returns the (possibly updated) live `LocalSessionId`.
    pub(super) fn ensure_agent_session_connected(
        &self,
        local_id: LocalSessionId,
        cx: &mut ChatContext<'_>,
    ) -> LocalSessionId {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::ensure_session_connected(&cwd, local_id, &mut cx.chats())
    }

    /// Binds this window to its active workspace inside [`AgentRegistry`].
    pub fn sync_workspace_chat_store(&mut self, window: &Window, cx: &mut ChatContext<'_>) {
        let _ = window;
        let cwd = normalize_workspace_path(&self.active_agent_cwd());
        // The project opens again once its folder is renamed.
        if creso_ui_shared::moving_folder::is_moving(&cwd, cx) {
            return;
        }
        if self.agent_state(cx).attached_cwd.as_deref() == Some(cwd.as_path()) {
            return;
        }
        if let Some(previous_cwd) = self.update_agent_state(cx, |agents| agents.attached_cwd.take())
        {
            editor::detach_window(&previous_cwd, self.window_id(), cx);
            self.chat_project_left();
        }
        self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
        self.panel()
            .update(cx, super::AgentPanelView::close_archive_preview);
        self.update_agent_state(cx, |agents| agents.active_chat_id = None);
        self.update_agent_state(cx, |agents| agents.rail_selection.clear());
        self.update_agent_state(cx, |agents| agents.attached_cwd = Some(cwd.clone()));
        editor::attach_window(&cwd, self.window_id(), self.panel().downgrade().into(), cx);
        self.chat_project_changed(&cwd, cx);
        creso_ui_pilot::routines::RoutinesHub::project_opened(&cwd, cx);
        self.ensure_agent_ui_entries(cx);
        self.refresh_chat_search(cx);
    }

    /// Runs an active chat search again when this window still shows the project at `cwd`, for
    /// example once its chat store has loaded.
    pub fn refresh_chat_search_if_attached(&self, cwd: &Path, cx: &mut ChatContext<'_>) {
        if self.panel().read(cx).is_attached_to(cwd) {
            self.refresh_chat_search(cx);
        }
    }

    fn refresh_chat_search(&self, cx: &mut ChatContext<'_>) {
        super::AgentPanelView::refresh_chat_search(self.panel(), cx);
    }

    /// Resolves which installed+enabled provider should generate commit messages.
    pub fn resolve_commit_message_provider(&self, cx: &App) -> Option<ProviderId> {
        self.resolve_oneshot_provider(&self.config().commit_message_agent, cx)
    }

    /// Resolves the installed+enabled provider for a background task whose setting holds the
    /// provider id `configured`: that provider, else the only installed one, else the Agents
    /// default, else the first installed one.
    pub fn resolve_oneshot_provider(&self, configured: &str, cx: &App) -> Option<ProviderId> {
        let configured = ProviderId::parse(configured).filter(|provider| {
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

    /// Spawns a dock-hidden session for background tasks (AI commit message, inline edit).
    ///
    /// # Errors
    ///
    /// Fails with a message for the user when the session cannot start.
    pub fn spawn_ephemeral_agent_session(
        &self,
        request: EphemeralRequest,
        cx: &mut ChatContext<'_>,
    ) -> Result<LocalSessionId, ChatError> {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::spawn_ephemeral_session(
            &cwd,
            self.window_id().as_u64(),
            request,
            &mut cx.chats(),
        )
    }

    /// Spawns a fresh concurrent agent session for `provider` scoped to this workspace.
    ///
    /// If the previously active session is still unused (empty chat), it is discarded so a
    /// misclick on the wrong provider does not leave a dead tab behind.
    pub(crate) fn spawn_agent_session(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        if !self.agent_state(cx).profiles.is_provider_enabled(provider) {
            return;
        }
        if self.resolve_provider_binary(provider, cx).is_none() {
            self.set_error(tr!(
                "agents.shared.cli_is_not_installed_yet_install",
                provider = provider.display_name()
            ));
            self.open_provider_settings(window, cx);
            self.expand_provider(provider, window, cx);
            return;
        }

        let offers = self.target_offers();
        if !offers.is_empty() && !creso_ssh::is_remote(&self.bound_agent_cwd(cx)) {
            super::targets::pick_target(self, provider, offers, window, cx);
            return;
        }
        super::conversation::start_empty_chat(self, provider, window, cx);
    }

    pub(super) fn start_selected_chat(
        &mut self,
        provider: ProviderId,
        start: ChatStart,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let previous_active = self.active_agent_session_id(cx);
        let reuse_title = previous_active.and_then(|previous_id| {
            self.agent_session(previous_id, cx)
                .and_then(|s| s.is_unused().then(|| s.title.clone()))
        });
        let cwd = self.bound_agent_cwd(cx);

        match AgentRegistry::create_chat(
            &cwd,
            provider,
            None,
            start,
            None,
            reuse_title,
            &mut cx.chats(),
        ) {
            Ok(created) => {
                self.update_agent_state(cx, |agents| {
                    agents.ui_for_chat_mut(&created.chat_id);
                });
                self.update_agent_state(cx, |agents| agents.active_chat_id = Some(created.chat_id));
                self.panel().update(cx, |panel, cx| {
                    panel.close_archive_preview(cx);
                    panel.show_chat_stage(cx);
                });
                self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
                if !self.is_chat_fullscreen() && !self.config().agent_dock_visible {
                    self.config_mut().agent_dock_visible = true;
                    self.save_config(cx);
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
                self.set_error(err.text());
            }
        }
        cx.notify();
    }

    /// Opens the native context menu for an agent chat tab (Rename / Mark / Archive).
    pub(crate) fn open_agent_session_context_menu(
        &self,
        local_id: LocalSessionId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some(marked) = self
            .agent_session(local_id, cx)
            .map(|session| session.marked)
        else {
            return;
        };
        let mark_label = if marked {
            tr!("agents.sessions.remove_mark")
        } else {
            tr!("agents.sessions.mark_chat")
        };
        self.update_agent_state(cx, |agents| agents.context_menu_session = Some(local_id));
        self.select_agent_session(local_id, window, cx);
        self.focus_handle().focus(window, cx);
        NativeMenu::new()
            .menu(
                tr!("agents.sessions.rename_chat"),
                Box::new(RenameAgentChat),
            )
            .menu(mark_label, Box::new(ToggleAgentChatMark))
            .separator()
            .menu(
                tr!("agents.sessions.archive_chat"),
                Box::new(ArchiveAgentChat),
            )
            .show(position, window, cx);
    }

    /// Opens the rename modal for the chat targeted by the context menu (or the active chat).
    pub fn begin_rename_agent_chat(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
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

        let input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("agents.sessions.chat_name"),
                window,
                cx,
            )
        });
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

        self.open_rename_dialog(local_id, input, subscription, window, cx);
        cx.notify();
    }

    /// Applies the rename modal value to the live session and workspace chat store.
    pub fn submit_rename_agent_chat(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let Some((local_id, input)) = self.rename_dialog() else {
            return;
        };
        let title = clamp_chat_title(&input.read(cx).value());
        if title.is_empty() {
            return;
        }

        let cwd = self.bound_agent_cwd(cx);
        if AgentRegistry::rename_chat(&cwd, local_id, &title, &mut cx.chats()) {
            self.set_info(tr!("agents.sessions.chat_renamed"));
        }
        self.close_dialog(window, cx);
        self.focus_agent_prompt_if_visible(window, cx);
        cx.notify();
    }

    /// Marks the chat targeted by the context menu (or the active chat), or removes its mark.
    pub fn toggle_context_menu_agent_chat_mark(&self, cx: &mut ChatContext<'_>) {
        let local_id = self
            .update_agent_state(cx, |agents| agents.context_menu_session.take())
            .or_else(|| self.active_agent_session_id(cx));
        let Some(local_id) = local_id else {
            return;
        };
        let Some(marked) = self
            .agent_session(local_id, cx)
            .map(|session| session.marked)
        else {
            return;
        };
        AgentRegistry::set_chat_marked(
            &self.bound_agent_cwd(cx),
            local_id,
            !marked,
            &mut cx.chats(),
        );
    }

    /// Archives the chat targeted by the context menu (or the active chat).
    pub fn archive_context_menu_agent_chat(&mut self, cx: &mut ChatContext<'_>) {
        let local_id = self
            .update_agent_state(cx, |agents| agents.context_menu_session.take())
            .or_else(|| self.active_agent_session_id(cx));
        if let Some(local_id) = local_id {
            self.archive_agent_session(local_id, cx);
        }
    }

    /// Archives an active agent chat (persists its full conversation to the workspace archive,
    /// stops its background subprocess, and removes it from active tabs).
    pub fn archive_agent_session(&mut self, local_id: LocalSessionId, cx: &mut ChatContext<'_>) {
        self.archive_agent_sessions(&[local_id], cx);
    }

    /// Archives several active chats, persisting the store once. Chats that cannot be archived
    /// right now (rewinding, store not loaded) stay. When the shown chat was archived, the view
    /// moves to a remaining chat.
    pub(crate) fn archive_agent_sessions(
        &mut self,
        local_ids: &[LocalSessionId],
        cx: &mut ChatContext<'_>,
    ) {
        let chats: Vec<(LocalSessionId, String)> = local_ids
            .iter()
            .filter_map(|&id| Some((id, self.agent_session(id, cx)?.chat_id.clone())))
            .collect();
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::archive_sessions(&cwd, local_ids, &mut cx.chats()).as_slice() {
            [] => {}
            [title] => self.set_info(tr!("agents.sessions.archived_chat", title)),
            titles => self.set_info(tr!("agents.sessions.archived_chats", count = titles.len())),
        }
        let removed: Vec<String> = chats
            .into_iter()
            .filter(|(id, _)| self.agent_session(*id, cx).is_none())
            .map(|(_, chat_id)| chat_id)
            .collect();
        if !removed.is_empty() {
            let shown_removed = self
                .agent_state(cx)
                .active_chat_id
                .as_ref()
                .is_some_and(|active| removed.contains(active));
            let next_chat = self
                .visible_agent_sessions(cx)
                .last()
                .map(|s| s.chat_id.clone());
            self.update_agent_state(cx, |agents| {
                for chat_id in &removed {
                    agents.ui_by_chat.remove(chat_id);
                }
                if shown_removed {
                    agents.active_chat_id = next_chat;
                }
            });
        }
        cx.notify();
    }

    /// Click on a chat row. In the fullscreen rail (`full_width`), Shift extends and Cmd/Ctrl
    /// toggles the selection without switching chats; a plain click opens the chat.
    pub(crate) fn click_agent_session_row(
        &self,
        local_id: LocalSessionId,
        full_width: bool,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let chat_id = full_width
            .then(|| self.agent_session(local_id, cx).map(|s| s.chat_id.clone()))
            .flatten();
        let Some(chat_id) = chat_id else {
            self.show_session(local_id, window, cx);
            return;
        };
        let mods = event.modifiers();
        if mods.shift || creso_ui_shared::actions::is_command_click(mods) {
            let order = self.panel().read(cx).rail_chat_order(cx);
            let order: Vec<&str> = order.iter().map(String::as_str).collect();
            self.update_agent_state(cx, |agents| {
                if mods.shift {
                    agents.rail_selection.select_range(&order, &chat_id);
                } else {
                    agents.rail_selection.toggle(&chat_id);
                }
            });
            return;
        }
        // Opening the chat below notifies the panel; a lone selection draws no marks.
        self.panel().update(cx, |panel, _| {
            panel.state.rail_selection.select_only(&chat_id);
        });
        self.show_session(local_id, window, cx);
    }

    /// Archive button of a chat row. In the fullscreen rail, a selected row archives every
    /// selected chat; any other row archives only itself.
    pub(crate) fn archive_agent_session_row(
        &mut self,
        local_id: LocalSessionId,
        full_width: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let targets = if full_width {
            self.rail_archive_targets(local_id, cx)
        } else {
            Vec::new()
        };
        if targets.len() < 2 {
            self.archive_agent_session(local_id, cx);
            return;
        }
        self.archive_agent_sessions(&targets, cx);
        self.update_agent_state(cx, |agents| agents.rail_selection.clear());
    }

    fn rail_archive_targets(
        &self,
        local_id: LocalSessionId,
        cx: &ChatContext<'_>,
    ) -> Vec<LocalSessionId> {
        let panel = self.panel().read(cx);
        let Some(runtime) = panel.runtime(cx) else {
            return Vec::new();
        };
        let Some(clicked) = runtime.session(local_id).map(|s| s.chat_id.as_str()) else {
            return Vec::new();
        };
        let order = panel.rail_chat_order(cx);
        let order: Vec<&str> = order.iter().map(String::as_str).collect();
        panel
            .state
            .rail_selection
            .action_targets(&order, clicked)
            .into_iter()
            .filter_map(|chat_id| runtime.session_by_chat_id(chat_id))
            .map(|session| session.local_id)
            .collect()
    }

    /// Restores an archived workspace chat with its full saved messages and reconnects the CLI.
    pub(crate) fn restore_archived_chat(
        &self,
        chat_id: &str,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let target = cwd.clone();
        let workspace = cx.handle();
        let handle = window.window_handle();
        AgentRegistry::restore_archived_chat(&cwd, chat_id, &mut cx.chats(), move |result, cx| {
            let finish = move |cx: &mut App| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = workspace.update(cx, |this, cx| {
                        if this.bound_agent_cwd(cx) == target {
                            this.finish_restoring_archived_chat(result, window, cx);
                        }
                    });
                });
            };
            cx.defer(|cx| with_app(cx, finish));
        });
    }

    /// Stops restoring an archived chat; it stays archived and its agent is closed.
    pub(crate) fn cancel_archive_restore(&self, chat_id: &str, cx: &mut ChatContext<'_>) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::cancel_archive_restore(&cwd, chat_id, &mut cx.chats());
        cx.notify();
    }

    fn finish_restoring_archived_chat(
        &mut self,
        result: Result<String, ChatError>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        match result {
            Ok(restored_chat_id) => {
                self.update_agent_state(cx, |agents| {
                    agents.ui_for_chat_mut(&restored_chat_id);
                });
                self.update_agent_state(cx, |agents| {
                    agents.active_chat_id = Some(restored_chat_id);
                });
                self.panel()
                    .update(cx, super::AgentPanelView::close_archive_preview);
                self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
                if !self.is_chat_fullscreen() && !self.config().agent_dock_visible {
                    self.config_mut().agent_dock_visible = true;
                    self.save_config(cx);
                }
                self.focus_agent_prompt_input(window, cx);
            }
            Err(ChatError::RestoreCancelled) => {}
            Err(err) => {
                self.set_error(err.text());
                if matches!(err, ChatError::CliNotInstalled(_)) {
                    self.open_provider_settings(window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Permanently deletes an archived chat from the workspace store.
    pub fn delete_archived_chat(&mut self, chat_id: &str, cx: &mut ChatContext<'_>) {
        let cwd = self.bound_agent_cwd(cx);
        if AgentRegistry::delete_archived_chat(&cwd, chat_id, &mut cx.chats()) {
            self.set_info(tr!("agents.sessions.deleted_archived_chat"));
        }
        cx.notify();
    }

    pub(crate) fn delete_archived_chats(&mut self, chat_ids: &[String], cx: &mut ChatContext<'_>) {
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::delete_archived_chats(&cwd, chat_ids, &mut cx.chats()) {
            0 => {}
            1 => self.set_info(tr!("agents.sessions.deleted_1_archived_chat")),
            n => self.set_info(tr!("agents.sessions.deleted_archived_chats", n)),
        }
        cx.notify();
    }

    pub(super) fn active_agent_cwd(&self) -> PathBuf {
        self.project_root()
            .map(Path::to_path_buf)
            .or_else(|| {
                self.active_document()
                    .and_then(creso_core::Document::path)
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }
}
