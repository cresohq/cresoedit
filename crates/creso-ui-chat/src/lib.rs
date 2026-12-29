//! Native GPUI Multi-Agent UI: mirrored Agent Dock, Fullscreen AI Workspace, parallel sessions,
//! workspace-scoped chat persistence & archive, searchable model picker, voice dictation,
//! drag-and-drop file context, auto-approve mode, and live working timer.
//!
//! Domain state (`AgentHub`, `WorkspaceChatStore`, live `AgentSessionState`s, and CLI cache)
//! lives in the global [`creso_ui_agents::agent_registry::AgentRegistry`] and
//! [`creso_ui_agents::agent_registry::SharedCliState`]. [`AgentPanelState`] holds only window-local UI state.

#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

macro_rules! render_span {
    ($name:literal) => {
        creso_ui_shared::render_span!($name);
    };
}

mod account_login;
mod api_key;
mod api_key_choice;
mod archive;
mod archive_clear;
mod archive_preview;
mod chat_column;
mod chat_search;
mod chip_preview;
mod cli;
mod cli_toast;
mod command_menu;
mod config;
mod context;
mod conversation;
mod dictation_text;
mod dictation_waveform;
mod dock;
mod dock_row;
mod event_ui;
mod events;
mod file_mention;
mod file_picker;
mod fullscreen_rail;
mod host;
mod inline_attachments;
mod input;
mod labels;
mod linked_paths;
pub mod live_voice;
mod option_picker;
#[cfg(feature = "test-support")]
mod perf_support;
mod profiles;
mod provider_icon;
mod rail_selection;
pub mod read_aloud;
mod rewind;
mod schedule;
mod selectable_markdown;
mod session_tab;
mod sessions;
mod settings_view;
mod skills;
mod speech;
pub mod speech_models;
pub(crate) mod stage;
mod state;
mod surface;
mod tab_strip;
mod targets;
mod text_handoff;
mod view;
pub mod whisper_recognizer;

use creso_ui_agents::editor::{self, AppChats as _};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use creso_agents::{
    ALL_PROVIDERS, AgentProfilesConfig, ContextAttachment, LocalSessionId, ProviderId,
};
use creso_kit::component::input::{InputState, TextareaState};
use creso_kit::component::speech::SpeechState;
use creso_kit::{App, AppContext, Entity, SharedString, Subscription, Window};
use creso_ui_agents::editor::AgentHost;
use creso_ui_shared::clock_format::is_12_hour;

use creso_ui_agents::agent_registry::{
    AgentRegistry, WorkspaceAgentRuntime, normalize_workspace_path,
};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

pub use account_login::AccountCodeForm;
pub use api_key::{ApiKeyForm, open_settings_page as open_api_key_settings};
pub use cli_toast::CliUpdateLater;
pub use context::{ChatContext, ChatHandle, ChatRenderContext};
pub use conversation::ChatDiffOpenMode;
pub(crate) use events::mark_exited;
pub use host::{Chat, ChatHost, ChatSettingsPage, TargetDiff};
use input::CapturedEditorCopy;
pub use provider_icon::provider_icon;
pub(crate) use schedule::ScheduleTimePicker;
pub use settings_view::{
    ProviderSettings, agent_provider_cards_visible, claude_settings_visible, codex_accounts_visible,
};
pub(crate) use state::{AgentSessionState, CliTaskProgress};
pub use surface::{
    AgentPanelLayout, AgentPanelView, AgentStatusBadge, ChatServices, ChatWindowState,
};
pub use view::{AGENT_BAR_REMS, AgentSessionRef, SessionViewUi};

use state::SpeechCancelMode;

/// Window-local multi-agent UI state (composer, selection, scroll timelines, voice dictation,
/// option picker, and profile input boxes).
pub struct AgentPanelState {
    config: config::AgentPanelConfig,
    pub profiles: AgentProfilesConfig,
    /// Canonical workspace path currently attached in [`AgentRegistry`] for this window.
    pub(crate) attached_cwd: Option<PathBuf>,
    /// Stable chat ID (`StoredChat::id`) currently selected in this window's Agent Dock / Fullscreen.
    pub active_chat_id: Option<String>,
    /// The tip in a new chat of this window.
    chat_tip: Option<conversation::ShownTip>,
    /// Per-chat window-local UI state (timelines, expanded cards, inline edits, opened plan docs).
    pub ui_by_chat: HashMap<String, SessionViewUi>,
    /// Monotonic counter bumped whenever Git status refreshes so per-chat numstats revalidate.
    pub(crate) git_stats_epoch: u64,
    inline_attachment_seq: u64,
    last_editor_copy: Option<CapturedEditorCopy>,
    /// Inline attachments keyed by the `InlineToken` IDs currently referenced in `prompt_input`.
    pub(crate) inline_attachments: HashMap<String, ContextAttachment>,
    /// Open HH:MM picker — when set, the next composer send schedules for that local time.
    pub(crate) schedule_picker: Option<ScheduleTimePicker>,
    pub show_archive_drawer: bool,
    pub(crate) archive_filter: Option<ProviderId>,
    /// Session targeted by the latest agent-tab context menu (Rename / Archive).
    pub(crate) context_menu_session: Option<LocalSessionId>,
    /// Chats selected with Shift/Cmd-click in the fullscreen rail's active list.
    pub(crate) rail_selection: rail_selection::RailSelection,
    pub prompt_input: Entity<TextareaState>,
    expanded_skill_draft: Option<(LocalSessionId, SharedString)>,
    pub(crate) skill_command_error: Option<String>,
    skill_picker: skills::SkillPicker,
    pub speech_state: Entity<SpeechState>,
    speech_sub: Subscription,
    speech_locale: Option<&'static str>,
    /// How the next [`SpeechEvent::Cancelled`](creso_kit::component::speech::SpeechEvent::Cancelled) should be reported.
    speech_cancel_mode: SpeechCancelMode,
    /// After Local Whisper finishes transcribing, send this session's prompt.
    speech_send_after_final: Option<LocalSessionId>,
    pub(crate) new_profile_inputs: BTreeMap<ProviderId, Entity<InputState>>,
}

impl std::fmt::Debug for AgentPanelState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPanelState").finish_non_exhaustive()
    }
}

impl AgentPanelState {
    pub(crate) fn new(
        config: &creso_core::AppConfig,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) -> Self {
        let prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .localized_placeholder(
                    || tr!("agents.agent_panel.ask_the_agent_type_for_commands"),
                    window,
                    cx,
                )
        });

        let speech_locale = speech::persisted_speech_locale(config.speech_locale.as_deref());
        crate::whisper_recognizer::WhisperDictation::set_vocabulary(&config.speech_vocabulary, cx);
        let (speech_state, speech_sub) =
            Self::new_speech_state(&config.speech_model, speech_locale, window, cx);

        let mut new_profile_inputs = BTreeMap::new();
        for provider in ALL_PROVIDERS {
            if provider.supports_isolated_profiles() {
                let placeholder = move || {
                    tr!(
                        "agents.agent_panel.new_account_name_e_g_work",
                        provider = provider.display_name()
                    )
                };
                let entity = cx.new(|cx| {
                    InputState::new(window, cx).localized_placeholder(placeholder, window, cx)
                });
                new_profile_inputs.insert(provider, entity);
            }
        }

        Self {
            config: config.into(),
            profiles: cx.global::<SharedAgentProfiles>().config.clone(),
            attached_cwd: None,
            active_chat_id: None,
            chat_tip: None,
            ui_by_chat: HashMap::new(),
            git_stats_epoch: 0,
            inline_attachment_seq: 0,
            last_editor_copy: None,
            inline_attachments: HashMap::new(),
            schedule_picker: None,
            show_archive_drawer: false,
            archive_filter: None,
            context_menu_session: None,
            rail_selection: rail_selection::RailSelection::default(),
            prompt_input,
            expanded_skill_draft: None,
            skill_command_error: None,
            skill_picker: skills::SkillPicker::default(),
            speech_state,
            speech_sub,
            speech_locale,
            speech_cancel_mode: SpeechCancelMode::Discard,
            speech_send_after_final: None,
            new_profile_inputs,
        }
    }

    fn reconcile_chats(&mut self, chat_ids: &[&str]) {
        for chat_id in chat_ids {
            if !self.ui_by_chat.contains_key(*chat_id) {
                self.ui_by_chat
                    .insert((*chat_id).to_owned(), SessionViewUi::default());
            }
        }
        let selection_is_valid = self
            .active_chat_id
            .as_deref()
            .is_some_and(|id| chat_ids.contains(&id));
        if !selection_is_valid {
            self.active_chat_id = chat_ids.last().map(|id| (*id).to_owned());
        }
        self.rail_selection.retain_listed(chat_ids);
    }

    pub(crate) fn ui_for_chat_mut(&mut self, chat_id: &str) -> &mut SessionViewUi {
        self.ui_by_chat.entry(chat_id.to_owned()).or_default()
    }
}

impl Chat {
    pub fn agent_state<'a>(&self, cx: &'a App) -> &'a AgentPanelState {
        &self.panel().read(cx).state
    }

    pub fn update_agent_state<R>(
        &self,
        cx: &mut App,
        update: impl FnOnce(&mut AgentPanelState) -> R,
    ) -> R {
        self.panel().update(cx, |panel, cx| {
            let result = update(&mut panel.state);
            cx.notify();
            result
        })
    }

    /// Attaches this window's active workspace to the global [`AgentRegistry`].
    pub fn init_agents_background(&mut self, window: &Window, cx: &mut ChatContext<'_>) {
        self.sync_workspace_chat_store(window, cx);
    }

    /// Detaches this window from its current workspace in [`AgentRegistry`] without tearing down
    /// pinned remote workspaces or other windows' active turns.
    pub fn detach_workspace_agents(&self, cx: &mut App) {
        if let Some(cwd) = self.update_agent_state(cx, |agents| agents.attached_cwd.take()) {
            editor::detach_window(&cwd, self.window_id(), cx);
        }
    }

    /// Canonical path currently bound to the global [`AgentRegistry`] for this window.
    pub fn bound_agent_cwd(&self, cx: &App) -> PathBuf {
        self.agent_state(cx)
            .attached_cwd
            .clone()
            .unwrap_or_else(|| normalize_workspace_path(&self.active_agent_cwd()))
    }

    /// Read-only handle to this window's workspace runtime inside [`AgentRegistry`].
    pub fn agent_runtime<'a>(&self, cx: &'a App) -> Option<&'a WorkspaceAgentRuntime> {
        let cwd = self.bound_agent_cwd(cx);
        cx.chat_state::<AgentRegistry>()?.workspace(&cwd)
    }

    /// All non-ephemeral sessions for enabled providers in this window's workspace.
    pub(crate) fn visible_agent_sessions<'a>(&self, cx: &'a App) -> Vec<&'a AgentSessionState> {
        let Some(rt) = self.agent_runtime(cx) else {
            return Vec::new();
        };
        rt.sessions
            .iter()
            .filter(|s| {
                !s.ephemeral
                    && self
                        .agent_state(cx)
                        .profiles
                        .is_provider_enabled(s.provider)
            })
            .collect()
    }

    /// Looks up a single session state in this window's workspace by `local_id`.
    pub fn agent_session<'a>(
        &self,
        local_id: LocalSessionId,
        cx: &'a App,
    ) -> Option<&'a AgentSessionState> {
        self.agent_runtime(cx)?.session(local_id)
    }

    /// Returns the currently selected session's live `LocalSessionId`, if any.
    pub fn active_agent_session_id(&self, cx: &App) -> Option<LocalSessionId> {
        let chat_id = self.agent_state(cx).active_chat_id.as_deref()?;
        self.agent_runtime(cx)?
            .session_by_chat_id(chat_id)
            .filter(|s| {
                self.agent_state(cx)
                    .profiles
                    .is_provider_enabled(s.provider)
            })
            .map(|s| s.local_id)
    }

    /// Combines the global [`AgentSessionState`] with this window's [`SessionViewUi`].
    pub(crate) fn agent_session_ref<'a>(
        &'a self,
        local_id: LocalSessionId,
        cx: &'a App,
    ) -> Option<AgentSessionRef<'a>> {
        let state = self.agent_session(local_id, cx)?;
        let ui = self.agent_state(cx).ui_by_chat.get(&state.chat_id)?;
        Some(AgentSessionRef { state, ui })
    }

    /// Updates window-local UI for a live chat.
    pub(crate) fn update_agent_ui<R>(
        &self,
        local_id: LocalSessionId,
        cx: &mut App,
        update: impl FnOnce(&mut SessionViewUi) -> R,
    ) -> Option<R> {
        let chat_id = self.agent_session_or_preview(local_id, cx)?.chat_id.clone();
        Some(self.update_agent_state(cx, |agents| update(agents.ui_for_chat_mut(&chat_id))))
    }

    /// Like `agent_session`, but also finds an open archive preview. Only for actions
    /// that read a message or change how it is shown.
    pub(crate) fn agent_session_or_preview<'a>(
        &self,
        local_id: LocalSessionId,
        cx: &'a App,
    ) -> Option<&'a AgentSessionState> {
        self.agent_session(local_id, cx)
            .or_else(|| self.panel().read(cx).preview_session(local_id))
    }

    pub(crate) fn ensure_agent_ui_entries(&self, cx: &mut App) {
        self.panel()
            .update(cx, |panel, cx| panel.reconcile_visible_chats(cx));
    }

    /// Syncs `active_chat_id` after async store hydration finishes.
    pub fn reconcile_active_chat_selection(
        &self,
        visible_chat_ids: &[String],
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        self.update_agent_state(cx, |agents| {
            agents.reconcile_chats(
                &visible_chat_ids
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            );
        });
        if self.config().agent_dock_visible || self.is_chat_fullscreen() {
            self.focus_agent_prompt_if_visible(window, cx);
        }
    }
}

/// The saved settings, for code that has no workspace at hand.
pub(crate) fn config(cx: &App) -> Option<&creso_core::AppConfig> {
    AgentHost::get(cx).and_then(|host| (host.config)(cx))
}

/// Whether times are shown with twelve hours.
fn twelve_hour(cx: &App) -> bool {
    config(cx).is_some_and(|config| is_12_hour(config.clock_format))
}
