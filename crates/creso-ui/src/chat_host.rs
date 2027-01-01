//! Connects the chat to this window's workspace: what the chat may ask of it, and how the rest of
//! the window reaches the chat.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_channel::Receiver;
use creso_agents::BackgroundTaskState;
use creso_chats_client::copy::ChatKey;
use creso_core::{AppConfig, CoreError, Document, DocumentId, LanguageId};
use creso_git::GitRepo;
use creso_kit::component::input::{EditorState, InputState};
use creso_kit::{
    App, Context, Entity, FocusHandle, Focusable as _, Subscription, WeakEntity, Window, WindowId,
};
use creso_projects::ProjectFile;

use crate::git_panel::AiCommitGenState;
use crate::modals::ActiveModal;
use crate::pilot::PilotProject;
use crate::settings_modal::{SettingsCategory, set_chat_tips};
use crate::terminal_panel::FollowedTask;
use crate::workspace::{CresoWorkspace, merge_conflicts, navigation, pull_requests};
use creso_ui_agents::targets::Offer;
use creso_ui_chat::{
    AgentPanelView, AgentStatusBadge, Chat, ChatContext, ChatDiffOpenMode, ChatHost,
    ChatRenderContext, ChatServices, ChatSettingsPage, ChatWindowState, ProviderSettings,
    TargetDiff,
};

/// What the workspace keeps for the chat besides its panel.
pub(crate) struct ChatWiring {
    pub(crate) state: ChatWindowState,
    /// This workspace, for the calls of the chat that need its own context.
    workspace: WeakEntity<CresoWorkspace>,
}

impl ChatWiring {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) -> Self {
        let workspace = cx.weak_entity();
        let handle = creso_ui_chat::ChatHandle::new(workspace.clone());
        Self {
            state: ChatWindowState::new(window, &mut ChatContext::new(cx, handle)),
            workspace,
        }
    }
}

/// The parts of the window that the agent view's areas act on.
pub(crate) fn chat_services(cx: &Context<'_, CresoWorkspace>) -> ChatServices {
    ChatServices {
        github: Rc::new(crate::pull_requests::WorkspaceGitHubHost(cx.weak_entity())),
        window_actions: crate::pilot::window_actions(cx.weak_entity()),
    }
}

impl CresoWorkspace {
    /// The chat of this window, to read it.
    pub(crate) fn chat(&self) -> &Chat {
        self
    }

    /// Runs `update` on the chat of this window.
    pub(crate) fn with_chat<R>(
        &mut self,
        cx: &mut App,
        update: impl FnOnce(&mut Chat, &mut ChatContext<'_>) -> R,
    ) -> R {
        let handle = self.chat_wiring.state.handle().clone();
        update(self, &mut ChatContext::new(cx, handle))
    }

    /// The context for the methods of the chat that do not change the workspace itself.
    pub(crate) fn chat_cx<'a>(&self, cx: &'a mut App) -> ChatContext<'a> {
        ChatContext::new(cx, self.chat_wiring.state.handle().clone())
    }

    /// Puts the focus into the chat's prompt when the chat is on screen.
    pub(crate) fn focus_chat_prompt_if_visible(&self, window: &mut Window, cx: &mut App) {
        self.chat()
            .focus_agent_prompt_if_visible(window, &mut self.chat_cx(cx));
    }

    /// What drawing a part of the chat in this workspace needs.
    pub(crate) const fn chat_render_cx<'a>(&'a self, cx: &'a App) -> ChatRenderContext<'a> {
        ChatRenderContext::new(cx, self.chat_wiring.state.handle())
    }

    /// Runs `update` with this workspace's own context.
    fn with_cx<R>(
        &mut self,
        cx: &mut App,
        update: impl FnOnce(&mut Self, &mut Context<'_, Self>) -> R,
    ) -> R {
        let workspace = self.chat_wiring.workspace.clone();
        update(self, &mut Context::new_context(cx, workspace))
    }

    /// This workspace's own context, for its methods that do not change it.
    fn own_cx<'a>(&self, cx: &'a mut App) -> Context<'a, Self> {
        Context::new_context(cx, self.chat_wiring.workspace.clone())
    }
}

impl ChatHost for CresoWorkspace {
    fn panel(&self) -> &Entity<AgentPanelView> {
        &self.agent_panel
    }

    fn chat_window(&self) -> &ChatWindowState {
        &self.chat_wiring.state
    }

    fn chat_window_mut(&mut self) -> &mut ChatWindowState {
        &mut self.chat_wiring.state
    }

    fn window_id(&self) -> WindowId {
        self.window_id
    }

    fn set_status_badge(&mut self, badge: AgentStatusBadge) {
        self.status.badge = badge;
    }

    fn show_info(&mut self, message: String) {
        self.set_info(message);
    }

    fn show_error(&mut self, message: String) {
        self.set_error(message);
    }

    fn notice(&self) -> Option<&str> {
        self.status.message()
    }

    fn clear_info(&mut self) {
        self.clear_info_notice();
    }

    fn config(&self) -> &AppConfig {
        &self.config
    }

    fn config_mut(&mut self) -> &mut AppConfig {
        &mut self.config
    }

    fn save_config(&self, cx: &mut App) {
        self.persist_config_async(&mut self.own_cx(cx));
    }

    fn open_settings_page(&mut self, page: ChatSettingsPage, window: &mut Window, cx: &mut App) {
        let category = match page {
            ChatSettingsPage::Providers => SettingsCategory::Providers,
            ChatSettingsPage::Delegation => SettingsCategory::Delegation,
            ChatSettingsPage::Speech | ChatSettingsPage::Voice => SettingsCategory::Speech,
        };
        self.with_cx(cx, |ws, cx| ws.open_settings_at(category, window, cx));
        if page == ChatSettingsPage::Voice
            && let Some(settings) = self.modal.settings_mut()
        {
            settings
                .voice_scroll
                .get_or_insert_default()
                .scroll_to_bottom();
        }
    }

    fn turn_off_chat_tips(&mut self, cx: &mut App) {
        self.with_cx(cx, |ws, cx| set_chat_tips(ws, false, cx));
    }

    fn provider_settings(&self) -> Option<&ProviderSettings> {
        Some(&self.modal.settings()?.providers)
    }

    fn provider_settings_mut(&mut self) -> Option<&mut ProviderSettings> {
        Some(&mut self.modal.settings_mut()?.providers)
    }

    fn is_chat_fullscreen(&self) -> bool {
        self.agent_fullscreen_open
    }

    fn set_chat_fullscreen(&mut self, fullscreen: bool) {
        self.agent_fullscreen_open = fullscreen || self.is_away();
    }

    fn is_overview_open(&self) -> bool {
        self.navigation.overview_open
    }

    fn set_overview_open(&mut self, open: bool, cx: &mut App) {
        Self::set_overview_open(self, open, cx);
    }

    fn is_overview_hidden(&self) -> bool {
        self.navigation.overview_hidden
    }

    fn set_overview_hidden(&mut self, hidden: bool) {
        self.navigation.overview_hidden = hidden;
    }

    fn navigation_changed(&mut self, window: &Window, cx: &mut App) {
        self.with_cx(cx, |ws, cx| ws.keep_navigation(window, cx));
    }

    fn toggle_overview(&mut self, window: &mut Window, cx: &mut App) {
        self.with_cx(cx, |ws, cx| ws.toggle_overview(window, cx));
    }

    fn view_chosen(&mut self, window: &Window, cx: &mut App) {
        let agent = self.agent_fullscreen_open;
        self.with_cx(cx, |ws, cx| ws.choose_view(agent, window, cx));
    }

    fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        self.focus_active_editor(window, &mut self.own_cx(cx));
    }

    fn focus_center(&self, window: &mut Window, cx: &mut App) {
        if let Some(diff) = &self.git.active_diff
            && let Some(state) = &diff.state
        {
            state.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.focus_editor(window, cx);
        }
    }

    fn has_dialog(&self) -> bool {
        self.modal.active.is_some()
    }

    fn drop_dialog(&mut self) {
        self.modal.active = None;
    }

    fn close_dialog(&mut self, window: &mut Window, cx: &mut App) {
        self.with_cx(cx, |ws, cx| ws.dismiss_modal(window, cx));
    }

    fn open_rename_dialog(
        &mut self,
        id: ChatKey,
        input: Entity<InputState>,
        subscription: Subscription,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.with_cx(cx, |ws, cx| ws.cancel_theme_preview(window, cx));
        input.update(cx, |state, cx| state.focus(window, cx));
        self.modal.active = Some(ActiveModal::RenameAgentChat {
            chat: id,
            input,
            _subscription: subscription,
        });
    }

    fn rename_dialog(&self) -> Option<(ChatKey, &Entity<InputState>)> {
        match &self.modal.active {
            Some(ActiveModal::RenameAgentChat { chat, input, .. }) => Some((*chat, input)),
            _ => None,
        }
    }

    fn project_root(&self) -> Option<&Path> {
        self.explorer.root_path().or(self.explorer.away.as_deref())
    }

    fn project_files(&self) -> &[ProjectFile] {
        &self.explorer.quick_open_files
    }

    fn language_installed(&self, language: LanguageId) -> bool {
        Self::language_installed(self, language)
    }

    fn recent_paths(&self) -> Vec<PathBuf> {
        self.tabs
            .recent_documents()
            .into_iter()
            .filter_map(|doc| doc.path().map(Path::to_path_buf))
            .chain(self.tabs.recently_closed_paths().map(Path::to_path_buf))
            .collect()
    }

    fn documents(&self) -> &[Document] {
        self.tabs.documents()
    }

    fn document(&self, id: DocumentId) -> Option<&Document> {
        self.tabs.document(id)
    }

    fn active_document(&self) -> Option<&Document> {
        self.active_focused_document()
    }

    fn document_editor(&self, id: DocumentId) -> Option<&Entity<EditorState>> {
        self.editors.get(&id).map(|slot| &slot.state)
    }

    fn show_document(&mut self, id: DocumentId, window: &mut Window, cx: &mut App) {
        self.with_cx(cx, |ws, cx| ws.activate_open_tab(id, window, cx));
    }

    fn open_file(
        &mut self,
        path: PathBuf,
        position: Option<(usize, usize)>,
        window: &Window,
        cx: &mut App,
    ) {
        self.with_cx(cx, |ws, cx| {
            if ws.refuses_files(cx) {
                return;
            }
            if let Some((line, column)) = position {
                ws.open_file_at_location(path, line, column, window, cx);
            } else {
                navigation::record_jump_origin(ws, cx);
                ws.preview_file(path, true, None, window, cx);
            }
        });
    }

    fn open_markdown(
        &mut self,
        name: String,
        content: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> DocumentId {
        self.with_cx(cx, |ws, cx| {
            ws.open_markdown_preview(name, content, window, cx)
        })
    }

    fn reload_document(
        &mut self,
        id: DocumentId,
        path: &Path,
        loaded: Result<Document, CoreError>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.with_cx(cx, |ws, cx| {
            ws.reload_worktree_document(id, path, loaded, window, cx);
        });
    }

    fn refresh_project(&mut self, window: &Window, cx: &mut App) {
        self.with_cx(cx, |ws, cx| {
            ws.refresh_git_async(window, cx);
            ws.refresh_active_project(window, cx);
        });
    }

    fn unsaved_paths(&self) -> BTreeSet<PathBuf> {
        self.rewind_protected_paths()
    }

    fn undo_turn_changes(&mut self, id: ChatKey, prompt_id: u64, window: &Window, cx: &mut App) {
        self.with_cx(cx, |ws, cx| {
            ws.undo_agent_turn_changes(id, prompt_id, window, cx);
        });
    }

    fn repository_of(&self, path: &Path) -> Option<GitRepo> {
        self.git_repo_for_file_path(path)
    }

    fn open_file_diff(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        mode: ChatDiffOpenMode,
        window: &Window,
        cx: &mut App,
    ) {
        self.with_cx(cx, |ws, cx| {
            let (staged, untracked) = match mode {
                ChatDiffOpenMode::Conflict => {
                    return merge_conflicts::open_conflict(ws, &repo_root, &rel_path, window, cx);
                }
                ChatDiffOpenMode::Untracked => (false, true),
                ChatDiffOpenMode::Unstaged => (false, false),
                ChatDiffOpenMode::Staged => (true, false),
            };
            ws.git_open_diff_async(repo_root, rel_path, staged, untracked, window, cx);
        });
    }

    fn show_target_diff(&mut self, diff: TargetDiff, cx: &mut App) {
        self.with_cx(cx, |ws, cx| {
            pull_requests::show_parsed_diff(
                ws,
                diff.project,
                diff.title,
                diff.revision,
                diff.files,
                diff.fingerprint,
                cx,
            );
        });
    }

    fn terminal_selection(&self, window: &Window, cx: &App) -> Option<String> {
        if !self.terminal_open {
            return None;
        }
        let terminal = self.terminal.read(cx);
        terminal
            .is_focused(window)
            .then(|| terminal.selected_text())
            .flatten()
    }

    fn open_background_output(
        &mut self,
        task: FollowedTask,
        ended: Option<Receiver<BackgroundTaskState>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.with_cx(cx, |ws, cx| {
            Self::open_background_output(ws, task, ended, window, cx);
        });
    }

    fn create_skill(&mut self, name: &str, window: &mut Window, cx: &mut App) {
        self.with_cx(cx, |ws, cx| ws.create_skill_from_chat(name, window, cx));
    }

    fn target_offers(&self) -> Vec<Offer> {
        if self.is_away() {
            return Vec::new();
        }
        self.extensions.target_offers(self.window_id.as_u64())
    }

    fn pair_computer_again(&mut self, id: &str, window: &mut Window, cx: &mut App) {
        crate::overview::pair_again(id, window, cx);
    }

    fn attach_pilot_indicator(&self, pilot: Entity<PilotProject>, cx: &mut App) {
        self.sidebar_view
            .update(cx, |sidebar, cx| sidebar.set_pilot(pilot, cx));
    }

    fn chat_project_changed(&mut self, project: &Path, cx: &mut App) {
        if self.is_away() {
            return;
        }
        self.with_cx(cx, |ws, cx| {
            pull_requests::follow_project_pilot(ws, project, cx);
        });
    }

    fn chat_project_left(&mut self) {
        if self.git.ai_commit_gen.is_busy() {
            self.git.ai_commit_gen = AiCommitGenState::Idle;
            self.git.ai_commit_gen_repo = None;
        }
    }
}
