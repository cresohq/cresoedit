//! Window-facing session selection, creation, rename, archive, and workspace attachment.
//!
//! The chats themselves, their agents, and what is saved belong to the chat logic: this reads the
//! copy of it and sends commands ([`creso_ui_agents::chats`]).

use creso_chats_client::copy::{ChatKey, ProjectCopy};
use creso_chats_client::project::StoreLoadState;
use creso_chats_client::protocol::{Answer, ChatAction, Command, StartChat};
use creso_ui_agents::chats::{self, Answered};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::{Path, PathBuf};

use creso_agents::{ProviderId, clamp_chat_title};
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{App, AppContext, ClickEvent, Pixels, Point, Window};

use crate::away::project_key;
use crate::{Chat, ChatContext};
use creso_chats_client::words::ChatError;
use creso_ui_shared::actions::{ArchiveAgentChat, RenameAgentChat, ToggleAgentChatMark};

impl Chat {
    /// Selects an agent chat and shows it in the agent view.
    pub fn show_agent_chat(&self, chat_id: &str, window: &mut Window, cx: &mut ChatContext<'_>) {
        let mut chats = self.visible_agent_sessions(cx).into_iter();
        let chat = chats.find(|chat| chat.chat_id == chat_id);
        if let Some(chat_key) = chat.map(|chat| chat.chat_key) {
            self.show_session(chat_key, window, cx);
        }
    }

    /// Shows an agent chat, and the chat panel with it when neither that nor the agent view is
    /// open.
    pub fn reveal_agent_chat(
        &mut self,
        chat_id: &str,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        self.open_chat_panel(window, cx);
        self.show_agent_chat(chat_id, window, cx);
    }

    /// Shows the chat `chat_id` of this window's project, as soon as the saved chats are here.
    pub fn open_chat(&mut self, chat_id: &str, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.make_chat_visible(cx);
        let is_known = (self.visible_agent_sessions(cx).iter()).any(|chat| chat.chat_id == chat_id);
        if is_known {
            self.show_agent_chat(chat_id, window, cx);
            return;
        }
        self.update_agent_state(cx, |agents| {
            agents.wanted_chat = Some(chat_id.to_owned());
            agents.show_archive_drawer = false;
        });
        self.panel().update(cx, |panel, cx| {
            panel.close_archive_preview(cx);
            panel.show_chat_stage(cx);
        });
    }

    /// Shows an open chat in the fullscreen workspace.
    fn show_session(&self, chat_key: ChatKey, window: &mut Window, cx: &mut ChatContext<'_>) {
        self.panel()
            .update(cx, super::AgentPanelView::show_chat_stage);
        self.select_agent_session(chat_key, window, cx);
    }

    /// Opens the archive list in the agent panel (both Dock and agent view),
    /// clearing any active archive filter or preview.
    pub fn open_archive(&self, cx: &mut ChatContext<'_>) {
        self.panel()
            .update(cx, super::AgentPanelView::close_archive_preview);
        self.panel().update(cx, |panel, cx| {
            panel.show_chat_stage(cx);
            panel.chat_search_active = false;
            panel.rail_archive_open = true;
            if panel.state.config.rail_collapsed {
                panel.rail_peek = true;
            }
            cx.notify();
        });
        self.update_agent_state(cx, |agents| {
            agents.archive_filter = None;
            agents.show_archive_drawer = true;
        });
        cx.notify();
    }

    /// Selects an open agent tab in this window and pins its timeline to the bottom.
    pub(crate) fn select_agent_session(
        &self,
        chat_key: ChatKey,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some(chat_id) = self
            .visible_agent_sessions(cx)
            .into_iter()
            .find(|s| s.chat_key == chat_key)
            .map(|s| s.chat_id.clone())
        else {
            return;
        };
        self.update_agent_state(cx, |agents| {
            agents.wanted_chat = None;
            agents.active_chat_id = Some(chat_id.clone());
        });
        self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
        self.panel()
            .update(cx, super::AgentPanelView::close_archive_preview);
        // Leave the PR / Pilot view of the fullscreen workspace so the chat is visible.
        self.panel()
            .update(cx, super::AgentPanelView::show_chat_stage);
        self.update_agent_state(cx, |agents| {
            agents.ui_for_chat_mut(&chat_id).pin_timeline_to_bottom();
        });
        self.restore_draft(window, cx);
        self.refresh_active_chat_changed_files_stats(false, window, cx);
        chats::tell(Command::ParkIdle { except: None }, cx);
        let only_unknown = true;
        chats::act(chat_key, ChatAction::ReadUsage { only_unknown }, cx);
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// Shows the project of this window in its chat panel, and its chats.
    pub fn sync_workspace_chat_store(&mut self, cx: &mut ChatContext<'_>) {
        let cwd = project_key(&self.active_agent_cwd());
        // The project opens again once its folder is renamed.
        if creso_ui_shared::moving_folder::is_moving(&cwd, cx) {
            return;
        }
        if self.agent_state(cx).attached_cwd.as_deref() == Some(cwd.as_path()) {
            return;
        }
        let was_away = self.is_away(cx);
        if self.agent_state(cx).attached_cwd.is_some() {
            self.detach_workspace_agents(cx);
            self.chat_project_left();
        }
        self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
        self.panel()
            .update(cx, super::AgentPanelView::close_archive_preview);
        self.update_agent_state(cx, |agents| {
            if let Some(last) = agents.last_chats.get(&cwd) {
                agents.wanted_chat = Some(last.clone());
            }
        });
        self.update_agent_state(cx, |agents| agents.rail_selection.clear());
        self.update_agent_state(cx, |agents| agents.attached_cwd = Some(cwd.clone()));
        if was_away || self.is_away(cx) {
            self.panel().update(cx, super::AgentPanelView::leave_areas);
        }
        let loaded = |project: &ProjectCopy| project.load_state == StoreLoadState::Loaded;
        let were_here = chats::project(&cwd, cx).is_some_and(loaded);
        self.update_agent_state(cx, |agents| agents.chats_were_here = were_here);
        chats::open_project(cwd.clone(), self.window_id(), cx);
        self.hold_edited_prompts(true, cx);
        self.chat_project_changed(&cwd, cx);
        if !self.is_away(cx) {
            creso_ui_pilot::routines::RoutinesHub::project_opened(&cwd, cx);
        }
        self.ensure_agent_ui_entries(cx);
        self.refresh_chat_search(cx);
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
        let profiles = self.agent_state(cx).chat_profiles(cx);
        if !profiles.is_provider_enabled(provider) {
            return;
        }
        if !self.is_installed_there(provider, cx) {
            self.set_error(tr!(
                "agents.shared.cli_is_not_installed_yet_install",
                provider = provider.display_name()
            ));
            self.open_provider_setup(provider, window, cx);
            return;
        }

        let offers = self.target_offers();
        if !offers.is_empty()
            && !self.is_away(cx)
            && !creso_ssh::is_remote(&self.bound_agent_cwd(cx))
        {
            super::targets::pick_target(self, provider, offers, window, cx);
            return;
        }
        super::conversation::start_empty_chat(self, provider, window, cx);
    }

    /// Starts a chat and shows it. `then` runs once it is there, with its id. Otherwise the window
    /// says why it did not start.
    pub(super) fn start_selected_chat(
        &self,
        mut start: StartChat,
        window: &Window,
        cx: &mut ChatContext<'_>,
        then: impl FnOnce(&mut Self, &str, &mut Window, &mut ChatContext<'_>) + 'static,
    ) -> Option<ChatKey> {
        let previous = self.active_agent_session_id(cx);
        let unused = previous
            .and_then(|previous| self.agent_session(previous, cx))
            .filter(|chat| chat.is_unused());
        start.title = unused.map(|chat| chat.title.clone());
        let started = crate::next_chat::Started::now(start.provider);
        let title = start.title.clone();
        let title = title.unwrap_or_else(|| start.provider.display_name().to_owned());
        let project = self.bound_agent_cwd(cx);
        let shown_in = project.clone();
        let chat = cx.handle();
        let window = window.window_handle();
        chats::start(project, start, title, cx, move |answer, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = chat.update(cx, |this, cx| {
                    match answer {
                        Ok(Answer::Chat(chat_id)) if this.bound_agent_cwd(cx) == shown_in => {
                            this.update_agent_state(cx, |agents| {
                                agents.last_started.insert(shown_in, started);
                            });
                            this.show_started_chat(&chat_id, previous, window, cx);
                            then(this, &chat_id, window, cx);
                        }
                        Ok(_) => {}
                        Err(error) => this.set_error(error.text()),
                    }
                    cx.notify();
                });
            });
        })
    }

    /// Shows the new chat `chat_id`. The chat that was shown before goes if it is unused.
    fn show_started_chat(
        &mut self,
        chat_id: &str,
        previous: Option<ChatKey>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        self.update_agent_state(cx, |agents| {
            agents.ui_for_chat_mut(chat_id);
            agents.wanted_chat = None;
            agents.active_chat_id = Some(chat_id.to_owned());
            agents.show_archive_drawer = false;
        });
        self.panel().update(cx, |panel, cx| {
            panel.close_archive_preview(cx);
            panel.show_chat_stage(cx);
        });
        self.make_chat_visible(cx);
        let unused = previous
            .and_then(|previous| self.agent_session(previous, cx))
            .filter(|chat| chat.chat_id != chat_id && chat.is_unused());
        if let Some(unused) = unused.map(|chat| chat.chat_key) {
            self.archive_agent_session(unused, cx);
        }
        self.focus_agent_prompt_input(window, cx);
    }

    /// Shows the chat of a tab and opens its context menu.
    pub(crate) fn open_agent_session_context_menu(
        &self,
        chat_key: ChatKey,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        if self.agent_session(chat_key, cx).is_some() {
            self.select_agent_session(chat_key, window, cx);
            self.open_chat_menu(chat_key, position, window, cx);
        }
    }

    /// Opens the native context menu of a chat (Rename / Mark / Archive). The chat may be one of
    /// another project: the window stays where it is.
    pub fn open_chat_menu(
        &self,
        chat_key: ChatKey,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some((_, chat)) = chats::chat(chat_key, cx) else {
            return;
        };
        let mark_label = if chat.marked {
            tr!("agents.sessions.remove_mark")
        } else {
            tr!("agents.sessions.mark_chat")
        };
        self.update_agent_state(cx, |agents| agents.context_menu_session = Some(chat_key));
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
        let chat_key = self
            .update_agent_state(cx, |agents| agents.context_menu_session.take())
            .or_else(|| self.active_agent_session_id(cx));
        let Some(chat_key) = chat_key else {
            return;
        };
        let Some(title) = chats::chat(chat_key, cx).map(|(_, chat)| chat.title.clone()) else {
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

        self.open_rename_dialog(chat_key, input, subscription, window, cx);
        cx.notify();
    }

    /// Applies the rename modal value to the live session and workspace chat store.
    pub fn submit_rename_agent_chat(&mut self, window: &mut Window, cx: &mut ChatContext<'_>) {
        let Some((chat_key, input)) = self.rename_dialog() else {
            return;
        };
        let title = clamp_chat_title(&input.read(cx).value());
        if title.is_empty() {
            return;
        }

        cx.act(
            chat_key,
            ChatAction::Rename { title },
            |this, answer, cx| {
                match answer {
                    Ok(Answer::Changed(true)) => this.set_info(tr!("agents.sessions.chat_renamed")),
                    Ok(_) => return,
                    Err(error) => this.set_error(error.text()),
                }
                cx.notify();
            },
        );
        self.close_dialog(window, cx);
        self.focus_agent_prompt_if_visible(window, cx);
        cx.notify();
    }

    /// Marks the chat targeted by the context menu (or the active chat), or removes its mark.
    pub fn toggle_context_menu_agent_chat_mark(&self, cx: &mut ChatContext<'_>) {
        let chat_key = self
            .update_agent_state(cx, |agents| agents.context_menu_session.take())
            .or_else(|| self.active_agent_session_id(cx));
        let Some(chat_key) = chat_key else {
            return;
        };
        let Some(marked) = chats::chat(chat_key, cx).map(|(_, chat)| chat.marked) else {
            return;
        };
        cx.act_or_say(chat_key, ChatAction::Mark { marked: !marked });
    }

    /// Archives the chat targeted by the context menu (or the active chat).
    pub fn archive_context_menu_agent_chat(&mut self, cx: &mut ChatContext<'_>) {
        let chat_key = self
            .update_agent_state(cx, |agents| agents.context_menu_session.take())
            .or_else(|| self.active_agent_session_id(cx));
        if let Some(chat_key) = chat_key {
            self.archive_agent_session(chat_key, cx);
        }
    }

    /// Archives an active agent chat (persists its full conversation to the workspace archive,
    /// stops its background subprocess, and removes it from active tabs).
    pub fn archive_agent_session(&mut self, chat_key: ChatKey, cx: &mut ChatContext<'_>) {
        Self::archive_agent_sessions(&[chat_key], cx);
    }

    /// Archives several active chats of one project, persisting the store once. Chats that cannot
    /// be archived right now (rewinding, store not loaded) stay. When the shown chat was archived,
    /// the view moves to a remaining chat.
    pub(crate) fn archive_agent_sessions(keys: &[ChatKey], cx: &mut ChatContext<'_>) {
        let known: Vec<_> = (keys.iter())
            .filter_map(|&key| chats::chat(key, cx))
            .collect();
        let Some(project) = known.first().map(|(project, _)| project.to_path_buf()) else {
            return;
        };
        let chats: Vec<String> = (known.iter())
            .map(|(_, chat)| chat.chat_id.clone())
            .collect();
        let command = Command::Archive {
            project: project.clone(),
            chats: chats.clone(),
            unused_only: false,
        };
        cx.ask(command, move |this, answer, cx| {
            match answer {
                Ok(Answer::Titles(titles)) => match titles.as_slice() {
                    [] => {}
                    [title] => this.set_info(tr!("agents.sessions.archived_chat", title)),
                    titles => {
                        let count = titles.len();
                        this.set_info(tr!("agents.sessions.archived_chats", count = count));
                    }
                },
                Ok(_) => {}
                Err(error) => this.set_error(error.text()),
            }
            this.forget_archived(&project, &chats, cx);
            cx.notify();
        });
    }

    /// Drops what this window keeps for those of `chats` of `project` that are not open any more.
    fn forget_archived(&self, project: &Path, chats: &[String], cx: &mut ChatContext<'_>) {
        let open = |chat_id: &str| chats::chat_by_id(project, chat_id, cx).is_some();
        let removed: Vec<&String> = chats.iter().filter(|id| !open(id)).collect();
        if removed.is_empty() {
            return;
        }
        let is_shown = self.bound_agent_cwd(cx) == project;
        let next = self.visible_agent_sessions(cx).last().copied();
        let next = next.map(|chat| chat.chat_id.clone());
        self.update_agent_state(cx, |agents| {
            for chat_id in &removed {
                agents.ui_by_chat.remove(*chat_id);
            }
            let active = agents.active_chat_id.as_ref();
            if is_shown && active.is_some_and(|active| removed.contains(&active)) {
                agents.active_chat_id = next;
            }
        });
    }

    /// Click on a chat row. In the fullscreen rail (`full_width`), Shift extends and Cmd/Ctrl
    /// toggles the selection without switching chats; a plain click opens the chat.
    pub(crate) fn click_agent_session_row(
        &self,
        chat_key: ChatKey,
        full_width: bool,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let chat_id = full_width
            .then(|| self.agent_session(chat_key, cx).map(|s| s.chat_id.clone()))
            .flatten();
        let Some(chat_id) = chat_id else {
            self.show_session(chat_key, window, cx);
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
        self.show_session(chat_key, window, cx);
    }

    /// Archive button of a chat row. In the fullscreen rail, a selected row archives every
    /// selected chat; any other row archives only itself.
    pub(crate) fn archive_agent_session_row(
        &mut self,
        chat_key: ChatKey,
        full_width: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let targets = if full_width {
            self.rail_archive_targets(chat_key, cx)
        } else {
            Vec::new()
        };
        if targets.len() < 2 {
            self.archive_agent_session(chat_key, cx);
            return;
        }
        Self::archive_agent_sessions(&targets, cx);
        self.update_agent_state(cx, |agents| agents.rail_selection.clear());
    }

    fn rail_archive_targets(&self, chat_key: ChatKey, cx: &ChatContext<'_>) -> Vec<ChatKey> {
        let panel = self.panel().read(cx);
        let Some(runtime) = panel.runtime(cx) else {
            return Vec::new();
        };
        let Some(clicked) = runtime.chat(chat_key).map(|s| s.chat_id.as_str()) else {
            return Vec::new();
        };
        let order = panel.rail_chat_order(cx);
        let order: Vec<&str> = order.iter().map(String::as_str).collect();
        panel
            .state
            .rail_selection
            .action_targets(&order, clicked)
            .into_iter()
            .filter_map(|chat_id| runtime.chat_by_id(chat_id))
            .map(|session| session.chat_key)
            .collect()
    }

    /// Restores an archived workspace chat with its full saved messages and reconnects the CLI.
    pub(crate) fn restore_archived_chat(
        &self,
        chat_id: &str,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) {
        let project = self.bound_agent_cwd(cx);
        let target = project.clone();
        let command = Command::Restore {
            project,
            chat_id: chat_id.to_owned(),
        };
        cx.ask_in(window, command, move |this, answer, window, cx| {
            if this.bound_agent_cwd(cx) == target {
                this.finish_restoring_archived_chat(answer, window, cx);
            }
        });
    }

    /// Stops restoring an archived chat; it stays archived and its agent is closed.
    pub(crate) fn cancel_archive_restore(&self, chat_id: &str, cx: &mut ChatContext<'_>) {
        let command = Command::CancelRestore {
            project: self.bound_agent_cwd(cx),
            chat_id: chat_id.to_owned(),
        };
        chats::tell(command, cx);
    }

    fn finish_restoring_archived_chat(
        &mut self,
        result: Answered,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        match result {
            Ok(Answer::Chat(restored_chat_id)) => {
                self.update_agent_state(cx, |agents| {
                    agents.ui_for_chat_mut(&restored_chat_id);
                });
                self.update_agent_state(cx, |agents| {
                    agents.active_chat_id = Some(restored_chat_id);
                });
                self.panel()
                    .update(cx, super::AgentPanelView::close_archive_preview);
                self.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
                self.make_chat_visible(cx);
                self.focus_agent_prompt_input(window, cx);
            }
            Ok(_) | Err(ChatError::RestoreCancelled) => {}
            Err(err) => {
                self.set_error(err.text());
                if matches!(err, ChatError::CliNotInstalled(_)) && !self.is_away(cx) {
                    self.open_provider_settings(window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Permanently deletes an archived chat from the workspace store.
    pub fn delete_archived_chat(&self, chat_id: &str, cx: &mut ChatContext<'_>) {
        self.delete_archived(vec![chat_id.to_owned()], cx, |_| {
            String::from(tr!("agents.sessions.deleted_archived_chat"))
        });
    }

    pub(crate) fn delete_archived_chats(&self, chat_ids: &[String], cx: &mut ChatContext<'_>) {
        self.delete_archived(chat_ids.to_vec(), cx, |count| match count {
            1 => String::from(tr!("agents.sessions.deleted_1_archived_chat")),
            n => tr!("agents.sessions.deleted_archived_chats", n),
        });
    }

    /// Deletes archived chats and shows `notice` for the number that is gone.
    fn delete_archived(
        &self,
        chats: Vec<String>,
        cx: &mut ChatContext<'_>,
        notice: fn(usize) -> String,
    ) {
        let project = self.bound_agent_cwd(cx);
        let command = Command::DeleteArchived { project, chats };
        cx.ask(command, move |this, answer, cx| {
            match answer {
                Ok(Answer::Count(count)) if count > 0 => this.set_info(notice(count)),
                Ok(_) => return,
                Err(error) => this.set_error(error.text()),
            }
            cx.notify();
        });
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
