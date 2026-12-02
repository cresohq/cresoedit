//! Native GPUI Multi-Agent UI: mirrored Agent Dock, Fullscreen AI Workspace, parallel sessions,
//! workspace-scoped chat persistence & archive, searchable model picker, voice dictation,
//! drag-and-drop file context, auto-approve mode, and live working timer.
//!
//! Domain state (`AgentHub`, `WorkspaceChatStore`, live `AgentSessionState`s, and CLI cache)
//! lives in the global [`crate::agent_registry::AgentRegistry`] and
//! [`crate::agent_registry::SharedCliState`]. [`AgentPanelState`] holds only window-local UI state.

mod cli;
mod conversation;
mod dock;
mod events;
mod inline_attachments;
mod input;
mod linked_paths;
mod option_picker;
mod profiles;
mod rewind;
mod sessions;
mod settings_view;
mod skills;
mod speech;
mod state;
mod surface;
mod view;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use creso_agents::{
    ALL_PROVIDERS, AgentProfilesConfig, ContextAttachment, LocalSessionId, ProviderId, StoredChat,
};
use gpui_kit::component::input::{InputContent, InputState, TextareaState};
use gpui_kit::component::speech::SpeechState;
use gpui_kit::{App, AppContext, Context, Entity, SharedString, Subscription, Window};

use crate::agent_registry::{AgentRegistry, WorkspaceAgentRuntime, normalize_workspace_path};
use crate::app_state::SharedAgentProfiles;
use crate::workspace::CresoWorkspace;

pub(crate) use dock::provider_icon;
pub(crate) use events::{Effect, TurnOutcome, event_session_id, reduce_agent_event};
use input::CapturedEditorCopy;
pub(crate) use input::{QueueAction, queue_action};
pub(crate) use option_picker::ActiveOptionPicker;
pub(crate) use state::{AgentSessionState, CliTaskProgress};
pub(crate) use surface::{
    AgentSurfaces, create_agent_surfaces, should_notify_workspace_for_agent_update,
};
pub(crate) use view::{AgentSessionRef, SessionViewUi};

pub(crate) use dock::AgentDockResizeDrag;

use cli::CliUiState;
use state::SpeechCancelMode;

/// Window-local multi-agent UI state (composer, selection, scroll timelines, voice dictation,
/// option picker, and profile input boxes).
pub(crate) struct AgentPanelState {
    pub(crate) profiles: AgentProfilesConfig,
    /// Canonical workspace path currently attached in [`AgentRegistry`] for this window.
    pub(crate) attached_cwd: Option<PathBuf>,
    /// Stable chat ID (`StoredChat::id`) currently selected in this window's Agent Dock / Fullscreen.
    pub(crate) active_chat_id: Option<String>,
    /// Per-chat window-local UI state (timelines, expanded cards, inline edits, opened plan docs).
    pub(crate) ui_by_chat: HashMap<String, SessionViewUi>,
    /// Monotonic counter bumped whenever Git status refreshes so per-chat numstats revalidate.
    pub(crate) git_stats_epoch: u64,
    image_paste_seq: u64,
    inline_attachment_seq: u64,
    last_editor_copy: Option<CapturedEditorCopy>,
    /// Inline attachments keyed by the `InlineToken` IDs currently referenced in `prompt_input`.
    pub(super) inline_attachments: HashMap<String, ContextAttachment>,
    cli: CliUiState,
    pub(crate) fullscreen_open: bool,
    pub(crate) show_archive_drawer: bool,
    pub(crate) archive_filter: Option<ProviderId>,
    /// Session targeted by the latest agent-tab context menu (Rename / Archive).
    pub(crate) context_menu_session: Option<LocalSessionId>,
    pub(crate) option_picker: Option<ActiveOptionPicker>,
    pub(crate) option_picker_input: Entity<InputState>,
    _option_picker_sub: Subscription,
    pub(crate) prompt_input: Entity<TextareaState>,
    expanded_skill_draft: Option<(LocalSessionId, SharedString)>,
    pub(super) skill_command_error: Option<String>,
    skill_picker: skills::SkillPicker,
    _prompt_sub: Subscription,
    _prompt_observer: Subscription,
    pub(crate) speech_state: Entity<SpeechState>,
    speech_sub: Subscription,
    speech_observer: Subscription,
    speech_locale: Option<&'static str>,
    speech_prefix: InputContent,
    /// How the next [`SpeechEvent::Cancelled`](gpui_kit::component::speech::SpeechEvent::Cancelled) should treat the prompt/status.
    speech_cancel_mode: SpeechCancelMode,
    /// After Local Whisper finishes transcribing, send this session's prompt.
    speech_send_after_final: Option<LocalSessionId>,
    pub(crate) new_profile_inputs: BTreeMap<ProviderId, Entity<InputState>>,
    /// Render-isolated GPUI surfaces for the side Agent Dock and Fullscreen AI Workspace.
    pub(crate) surfaces: AgentSurfaces,
    /// Last `(working, approvals)` badge counts painted into the workspace status bar.
    pub(crate) last_notified_status_counts: (usize, usize),
}

impl AgentPanelState {
    pub(crate) fn new(
        config: &creso_core::AppConfig,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Self {
        let (prompt_input, prompt_sub) = Self::new_agent_prompt_input(window, cx);
        let prompt_observer = cx.observe(&prompt_input, |this, input, cx| {
            this.sync_skill_picker(&input, cx);
        });

        let (option_picker_input, option_picker_sub) = Self::new_option_picker_input(window, cx);

        let speech_locale = speech::persisted_speech_locale(config.speech_locale.as_deref());
        let (speech_state, speech_sub, speech_observer) = Self::new_speech_state(
            config.speech_engine,
            &config.speech_model,
            speech_locale,
            window,
            cx,
        );

        let mut new_profile_inputs = BTreeMap::new();
        for provider in ALL_PROVIDERS {
            if provider.supports_isolated_profiles() {
                let placeholder =
                    format!("New {} account name (e.g. Work)…", provider.display_name());
                let entity = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                new_profile_inputs.insert(provider, entity);
            }
        }

        let surfaces = create_agent_surfaces(cx);

        Self {
            profiles: cx.global::<SharedAgentProfiles>().config.clone(),
            attached_cwd: None,
            active_chat_id: None,
            ui_by_chat: HashMap::new(),
            git_stats_epoch: 0,
            image_paste_seq: 0,
            inline_attachment_seq: 0,
            last_editor_copy: None,
            inline_attachments: HashMap::new(),
            cli: CliUiState::default(),
            fullscreen_open: false,
            show_archive_drawer: false,
            archive_filter: None,
            context_menu_session: None,
            option_picker: None,
            option_picker_input,
            _option_picker_sub: option_picker_sub,
            prompt_input,
            expanded_skill_draft: None,
            skill_command_error: None,
            skill_picker: skills::SkillPicker::default(),
            _prompt_sub: prompt_sub,
            _prompt_observer: prompt_observer,
            speech_state,
            speech_sub,
            speech_observer,
            speech_locale,
            speech_prefix: InputContent::new(""),
            speech_cancel_mode: SpeechCancelMode::RestorePrompt,
            speech_send_after_final: None,
            new_profile_inputs,
            surfaces,
            last_notified_status_counts: (0, 0),
        }
    }

    pub(crate) fn ui_for_chat_mut(&mut self, chat_id: &str) -> &mut SessionViewUi {
        self.ui_by_chat.entry(chat_id.to_owned()).or_default()
    }
}

impl CresoWorkspace {
    /// Attaches this window's active workspace to the global [`AgentRegistry`].
    pub(crate) fn init_agents_background(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.sync_workspace_chat_store(window, cx);
    }

    /// Detaches this window from its current workspace in [`AgentRegistry`] without tearing down
    /// pinned remote workspaces or other windows' active turns.
    pub(crate) fn detach_workspace_agents(&mut self, cx: &mut App) {
        if let Some(cwd) = self.agents.attached_cwd.take() {
            AgentRegistry::detach_window(&cwd, self.window_id, cx);
        }
    }

    /// Canonical path currently bound to the global [`AgentRegistry`] for this window.
    pub(crate) fn bound_agent_cwd(&self) -> PathBuf {
        self.agents
            .attached_cwd
            .clone()
            .unwrap_or_else(|| normalize_workspace_path(&self.active_agent_cwd()))
    }

    /// Read-only handle to this window's workspace runtime inside [`AgentRegistry`].
    pub(crate) fn agent_runtime<'a>(&self, cx: &'a App) -> Option<&'a WorkspaceAgentRuntime> {
        let cwd = self.bound_agent_cwd();
        cx.try_global::<AgentRegistry>()?.workspace(&cwd)
    }

    /// All non-ephemeral sessions for enabled providers in this window's workspace.
    pub(crate) fn visible_agent_sessions<'a>(&self, cx: &'a App) -> Vec<&'a AgentSessionState> {
        let Some(rt) = self.agent_runtime(cx) else {
            return Vec::new();
        };
        rt.sessions
            .iter()
            .filter(|s| !s.ephemeral && self.agents.profiles.is_provider_enabled(s.provider))
            .collect()
    }

    /// All archived chats for enabled providers in this window's workspace.
    pub(crate) fn visible_archived_chats<'a>(&self, cx: &'a App) -> Vec<&'a StoredChat> {
        let Some(rt) = self.agent_runtime(cx) else {
            return Vec::new();
        };
        rt.chat_store
            .archived_chats()
            .into_iter()
            .filter(|chat| self.agents.profiles.is_provider_enabled(chat.provider))
            .collect()
    }

    /// Looks up a single session state in this window's workspace by `local_id`.
    pub(crate) fn agent_session<'a>(
        &self,
        local_id: LocalSessionId,
        cx: &'a App,
    ) -> Option<&'a AgentSessionState> {
        self.agent_runtime(cx)?.session(local_id)
    }

    /// Returns the currently selected session's live `LocalSessionId`, if any.
    pub(crate) fn active_agent_session_id(&self, cx: &App) -> Option<LocalSessionId> {
        let chat_id = self.agents.active_chat_id.as_deref()?;
        self.agent_runtime(cx)?
            .session_by_chat_id(chat_id)
            .filter(|s| self.agents.profiles.is_provider_enabled(s.provider))
            .map(|s| s.local_id)
    }

    /// Combines the global [`AgentSessionState`] with this window's [`SessionViewUi`].
    pub(crate) fn agent_session_ref<'a>(
        &'a self,
        local_id: LocalSessionId,
        cx: &'a App,
    ) -> Option<AgentSessionRef<'a>> {
        let state = self.agent_session(local_id, cx)?;
        let ui = self.agents.ui_by_chat.get(&state.chat_id)?;
        Some(AgentSessionRef { state, ui })
    }

    /// Mutable access to this window's UI state for `local_id`.
    pub(crate) fn agent_ui_mut(
        &mut self,
        local_id: LocalSessionId,
        cx: &App,
    ) -> Option<&mut SessionViewUi> {
        let chat_id = self.agent_session(local_id, cx)?.chat_id.clone();
        Some(self.agents.ui_for_chat_mut(&chat_id))
    }

    /// Returns `(working_or_connecting, waiting_for_approval)` counts for this window's workspace.
    pub(crate) fn agent_status_counts(&self, cx: &App) -> (usize, usize) {
        self.agent_runtime(cx)
            .map_or((0, 0), |rt| rt.status_counts(&self.agents.profiles))
    }

    /// Ensures every visible chat in the attached workspace has a window-local [`SessionViewUi`]
    /// entry and keeps `active_chat_id` valid before rendering.
    pub(crate) fn ensure_agent_ui_entries(&mut self, cx: &App) {
        let visible_ids: Vec<String> = self
            .visible_agent_sessions(cx)
            .into_iter()
            .map(|s| s.chat_id.clone())
            .collect();
        for chat_id in &visible_ids {
            self.agents.ui_by_chat.entry(chat_id.clone()).or_default();
        }
        let still_valid = self
            .agents
            .active_chat_id
            .as_ref()
            .is_some_and(|id| visible_ids.contains(id));
        if !still_valid {
            self.agents.active_chat_id = visible_ids.last().cloned();
        }
    }

    /// Syncs `active_chat_id` after async store hydration finishes.
    pub(crate) fn reconcile_active_chat_selection(
        &mut self,
        visible_chat_ids: &[String],
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        for chat_id in visible_chat_ids {
            self.agents.ui_by_chat.entry(chat_id.clone()).or_default();
        }
        let still_valid = self
            .agents
            .active_chat_id
            .as_ref()
            .is_some_and(|id| visible_chat_ids.contains(id));
        if !still_valid {
            self.agents.active_chat_id = visible_chat_ids.last().cloned();
        }
        if self.config.agent_dock_visible || self.agents.fullscreen_open {
            self.focus_agent_prompt_if_visible(window, cx);
        }
        cx.notify();
    }
}
