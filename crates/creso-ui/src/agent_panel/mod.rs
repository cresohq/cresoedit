//! Native GPUI Multi-Agent UI: mirrored Agent Dock, Fullscreen AI Workspace, parallel sessions,
//! workspace-scoped chat persistence & archive, searchable model picker, voice dictation,
//! drag-and-drop file context, auto-approve mode, and live working timer.

mod cli;
mod conversation;
mod dock;
mod events;
mod inline_attachments;
mod input;
mod linked_paths;
mod option_picker;
mod profiles;
mod remote;
mod rewind;
mod sessions;
mod settings_view;
mod skills;
mod speech;
mod state;
mod view;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use creso_agents::{
    ALL_PROVIDERS, AgentHub, AgentProfilesConfig, AgentRunState, CliStatus, CliTaskEvent,
    ContextAttachment, LocalSessionId, ProviderId, WorkspaceChatStore,
};
use gpui_kit::component::input::{InputContent, InputState, TextareaState};
use gpui_kit::component::speech::SpeechState;
use gpui_kit::{AppContext, Context, Entity, SharedString, Subscription, Task, Window};

use crate::app_state::SharedAgentProfiles;
use crate::workspace::CresoWorkspace;

pub(crate) use dock::provider_icon;
use input::CapturedEditorCopy;
pub(crate) use option_picker::ActiveOptionPicker;
pub(crate) use state::CliTaskProgress;

pub(crate) use dock::AgentDockResizeDrag;
pub(crate) use view::AgentSessionUi;

use cli::CliUiState;
use state::SpeechCancelMode;

/// Workspace-owned multi-agent state coordinating parallel sessions, local chat archive,
/// voice dictation, searchable model picker, and CLI lifecycle.
pub(crate) struct AgentPanelState {
    pub(crate) hub: AgentHub,
    pub(crate) profiles: AgentProfilesConfig,
    pub(crate) chat_store: WorkspaceChatStore,
    pub(crate) loaded_store_cwd: Option<PathBuf>,
    chat_save_revision: u64,
    saved_chat_revisions: Arc<Mutex<HashMap<PathBuf, u64>>>,
    chat_seq: u64,
    image_paste_seq: u64,
    inline_attachment_seq: u64,
    dormant_seq: u64,
    last_editor_copy: Option<CapturedEditorCopy>,
    /// Inline attachments keyed by the `InlineToken` IDs currently referenced in `prompt_input`.
    pub(super) inline_attachments: HashMap<String, ContextAttachment>,
    pub(crate) cli_statuses: BTreeMap<ProviderId, CliStatus>,
    pub(crate) cli_tasks: BTreeMap<ProviderId, CliTaskProgress>,
    cli: CliUiState,
    pub(crate) sessions: Vec<AgentSessionUi>,
    pub(crate) active_session: Option<LocalSessionId>,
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
    cli_task_tx: async_channel::Sender<CliTaskEvent>,
    cli_task_rx: async_channel::Receiver<CliTaskEvent>,
    pump_tasks: Vec<Task<()>>,
    timer_task: Option<Task<()>>,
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

        let (cli_task_tx, cli_task_rx) = async_channel::unbounded();

        Self {
            hub: AgentHub::new(),
            profiles: cx.global::<SharedAgentProfiles>().config.clone(),
            chat_store: WorkspaceChatStore::default(),
            loaded_store_cwd: None,
            chat_save_revision: 0,
            saved_chat_revisions: Arc::default(),
            chat_seq: 1,
            image_paste_seq: 0,
            inline_attachment_seq: 0,
            dormant_seq: 1_000_000,
            last_editor_copy: None,
            inline_attachments: HashMap::new(),
            cli_statuses: BTreeMap::new(),
            cli_tasks: BTreeMap::new(),
            cli: CliUiState::default(),
            sessions: Vec::new(),
            active_session: None,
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
            cli_task_tx,
            cli_task_rx,
            pump_tasks: Vec::new(),
            timer_task: None,
        }
    }

    pub(crate) fn status_counts(&self) -> (usize, usize) {
        let mut working = 0_usize;
        let mut approvals = 0_usize;
        // Include ephemeral sessions so background commit-message turns keep the timer alive.
        for session in &self.sessions {
            if !session.state.ephemeral
                && !self.profiles.is_provider_enabled(session.state.provider)
            {
                continue;
            }
            match session.state.run_state {
                AgentRunState::Working | AgentRunState::Connecting => {
                    working = working.saturating_add(1);
                }
                AgentRunState::WaitingForApproval => {
                    approvals = approvals.saturating_add(1);
                }
                AgentRunState::Idle | AgentRunState::Error => {}
            }
        }
        (working, approvals)
    }

    pub(crate) fn visible_sessions(&self) -> impl DoubleEndedIterator<Item = &AgentSessionUi> {
        let workspace = self.loaded_store_cwd.as_deref();
        self.sessions.iter().filter(move |session| {
            sessions::is_visible_workspace_session(
                session.state.ephemeral,
                self.profiles.is_provider_enabled(session.state.provider),
                session.state.cwd.as_path(),
                workspace,
            )
        })
    }

    pub(crate) fn session(&self, id: LocalSessionId) -> Option<&AgentSessionUi> {
        self.sessions.iter().find(|s| s.state.local_id == id)
    }

    pub(crate) fn session_mut(&mut self, id: LocalSessionId) -> Option<&mut AgentSessionUi> {
        self.sessions.iter_mut().find(|s| s.state.local_id == id)
    }
}

impl CresoWorkspace {
    /// Starts background GPUI event pumps, loads this workspace's chat archive, and probes CLIs.
    pub(crate) fn init_agents_background(&mut self, window: &Window, cx: &Context<'_, Self>) {
        let agent_rx = self.agents.hub.event_receiver();
        let agent_pump = cx.spawn(async move |weak, cx| {
            while let Ok(event) = agent_rx.recv().await {
                let updated = weak.update(cx, |this, cx| {
                    this.apply_agent_event(event, cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        });

        let cli_rx = self.agents.cli_task_rx.clone();
        let cli_pump = cx.spawn(async move |weak, cx| {
            while let Ok(event) = cli_rx.recv().await {
                let updated = weak.update(cx, |this, cx| {
                    this.apply_cli_task_event(event, cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        });

        self.agents.pump_tasks = vec![agent_pump, cli_pump];
        self.sync_workspace_chat_store(window, cx);
        self.refresh_cli_statuses_async(cx);
        Self::schedule_periodic_cli_refresh(cx);
    }

    /// Re-probes CLI versions every few hours so long-running sessions still see updates.
    fn schedule_periodic_cli_refresh(cx: &Context<'_, Self>) {
        const CLI_REFRESH_INTERVAL: Duration = Duration::from_hours(4);
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(CLI_REFRESH_INTERVAL).await;
                let Ok(()) = weak.update(cx, |this, cx| {
                    this.refresh_cli_statuses_async(cx);
                }) else {
                    break;
                };
            }
        })
        .detach();
    }

    fn ensure_working_timer_running(&mut self, cx: &Context<'_, Self>) {
        let (working, approvals) = self.agents.status_counts();
        if working == 0 && approvals == 0 {
            self.agents.timer_task = None;
            return;
        }
        if self.agents.timer_task.is_some() {
            return;
        }
        self.agents.timer_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        let (w, a) = this.agents.status_counts();
                        if w == 0 && a == 0 {
                            this.agents.timer_task = None;
                            false
                        } else {
                            cx.notify();
                            true
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub(crate) fn shutdown_all_agents(&mut self) {
        self.flush_live_agent_sessions_sync();
        self.agents.pump_tasks.clear();
        self.agents.timer_task = None;
        self.agents.hub.shutdown_all();
    }
}
