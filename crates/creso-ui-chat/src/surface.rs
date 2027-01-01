//! GPUI view for the docked and fullscreen agent panel.

use creso_chats_client::copy::ChatKey;
use creso_ui_agents::chats;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use creso_agents::{ArchivedChat, ProviderId};
use creso_core::AppConfig;
use creso_kit::{
    AnyView, App, AppContext as _, Context, Entity, EntityId, EventEmitter, FocusHandle,
    IntoElement, Render, Subscription, Window, WindowId,
};

use creso_kit::component::input::{InputEvent, InputState};
use creso_ui_git::pull_requests::PullRequestHost;
use creso_ui_pilot::WindowActions;

use super::archive_preview::ArchivePreview;
use super::chat_search::{ChatSearchFieldView, ChatSearchView, SearchActiveChanged};
use super::conversation::TimelineView;
use super::dictation_waveform::{DictationWaveformView, SpeechUiSnapshot, speech_ui_after_notify};
use super::file_picker::FileMenuView;
use super::option_picker::ActiveOptionPicker;
use super::tab_strip::ChatTabStripView;
use super::{AgentPanelState, AgentSessionRef, ChatCopy};
use crate::{Chat, ChatContext, ChatHandle};
use creso_chats_client::copy::ProjectCopy;
use creso_chats_client::project::{StatusCounts, StoreLoadState};
use creso_ui_shared::window_frame::{HeldCorners, WindowFrame};

/// Where the workspace shows the chat panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPanelLayout {
    Dock {
        window_fullscreen: bool,
        /// The list of all projects, in place of the chat.
        overview: Option<AnyView>,
    },
    Fullscreen {
        corners: HeldCorners,
        /// The list of all projects, in place of the chats of this one.
        overview: Option<AnyView>,
        terminal: Option<(creso_kit::AnyView, creso_kit::Pixels)>,
    },
}

/// What the workspace keeps for the chat besides the panel.
pub struct ChatWindowState {
    /// The handle of this workspace.
    pub(super) handle: ChatHandle,
    /// Where the workspace shows the panel, or `None` while it is hidden.
    layout: Option<AgentPanelLayout>,
    /// Width of the dock in pixels, shared with the panel. It needs no notification: a panel whose
    /// size changes is drawn again anyway.
    dock_width: Rc<Cell<f32>>,
    /// The open list of a long chat option, such as the models.
    pub option_picker: Option<ActiveOptionPicker>,
    pub(crate) option_picker_input: Entity<InputState>,
    _option_picker_sub: Subscription,
    /// The CLI update toast was closed with **Update** in this window for this run.
    pub(super) cli_update_toast_dismissed: bool,
}

impl std::fmt::Debug for ChatWindowState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatWindowState").finish_non_exhaustive()
    }
}

impl ChatWindowState {
    pub fn new(window: &mut Window, cx: &mut ChatContext<'_>) -> Self {
        let (option_picker_input, option_picker_sub) =
            Chat::new_agent_option_picker_input(window, cx);
        Self {
            handle: cx.handle(),
            layout: None,
            dock_width: Rc::default(),
            option_picker: None,
            option_picker_input,
            _option_picker_sub: option_picker_sub,
            cli_update_toast_dismissed: false,
        }
    }

    /// The handle of the workspace.
    pub const fn handle(&self) -> &ChatHandle {
        &self.handle
    }
}

/// Views and actions of the window that the areas of the agent view use.
pub struct ChatServices {
    pub github: Rc<dyn PullRequestHost>,
    pub window_actions: WindowActions,
}

impl std::fmt::Debug for ChatServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatServices").finish_non_exhaustive()
    }
}

pub(super) enum AgentPanelEvent {
    OpenFile(PathBuf),
    OpenGitDiff(PathBuf),
    RefreshChangedFiles,
    SendPrompt(ChatKey),
    ToggleFullscreen,
    /// The chat shown now has a message that was not sent.
    TakeBackDraft,
}

pub struct AgentPanelView {
    pub(super) state: AgentPanelState,
    pub(super) workspace: ChatHandle,
    pub(super) window_frame: Entity<WindowFrame>,
    pub(super) services: ChatServices,
    window_id: WindowId,
    pub(super) layout: Option<AgentPanelLayout>,
    /// See [`ChatWindowState::dock_width`].
    pub(super) dock_width: Rc<Cell<f32>>,
    /// The collapsed fullscreen chat sidebar is peeking out as a hover overlay.
    pub(super) rail_peek: bool,
    /// The archive is open in the fullscreen chat sidebar; closed, it is one row that costs
    /// nothing.
    pub(super) rail_archive_open: bool,
    /// Scroll state of the fullscreen sidebar's active chat list.
    pub(super) rail_scroll: super::fullscreen_rail::RailScroll,
    /// Mirrored speech status so composer render does not subscribe to level ticks.
    pub(super) speech_ui: SpeechUiSnapshot,
    /// Waveform entity: owns animation-frame / level redraws away from this panel.
    pub(super) dictation_waveform: Entity<DictationWaveformView>,
    /// The active chat's message list, cached apart from the rest of the panel.
    pub(super) timeline_view: Entity<TimelineView>,
    /// Notified once a second while a turn runs or prompts are scheduled. Drawn inside the
    /// conversation, it makes the panel render again for its elapsed and countdown labels without
    /// notifying the panel itself, which the cached timeline would rebuild for.
    pub(super) clock: Entity<ElapsedClock>,
    /// The dock's chat tabs, cached apart from the panel in Compact view so a sideways scroll
    /// renders only the strip.
    pub(super) tab_strip: Entity<ChatTabStripView>,
    /// The composer's `@` menu; it notifies only itself while its query changes.
    pub(super) file_menu: Entity<FileMenuView>,
    /// Focused while the composer's usage popover is open.
    pub(super) usage_menu_focus: FocusHandle,
    /// Set by a press on the refresh button next to the usage popover, so that press does not
    /// close the open popover.
    pub(super) usage_refresh_pressed: std::rc::Rc<std::cell::Cell<bool>>,
    /// Chat, pull requests, or Creso Pilot in the fullscreen stage.
    pub(super) stage_views: super::stage::StageViews,
    /// Search results across the project's chats (see [`super::chat_search`]).
    pub(super) chat_search: Entity<ChatSearchView>,
    pub(super) chat_search_field: Entity<ChatSearchFieldView>,
    /// The search field holds a query, so its results replace the chat list.
    pub(super) chat_search_active: bool,
    /// Notified instead of the panel when `chat_search_active` changes; see [`ElapsedClock`].
    pub(super) chat_search_marker: Entity<ElapsedClock>,
    /// An archived chat shown read-only in place of the active chat.
    pub(super) archive_preview: Option<ArchivePreview>,
    /// Bumped when a preview is requested or closed, so a load that finishes late is dropped.
    pub(super) archive_preview_request: u64,
    /// The notices the user hid.
    pub(super) hidden_notices: std::collections::HashSet<super::notices::Notice>,
    /// Whether the composer has no text or inline tokens. Updated on input changes so `render`
    /// never reads `prompt_input`.
    pub(super) composer_fill: super::prompt_suggestion::ComposerFill,
    /// The suggestion whose preview is `prompt_input`'s placeholder at the moment, if any.
    pub(super) placeholder_suggestion: Option<String>,
    /// Interface language when [`Self::placeholder_suggestion`] was last synced, so a language
    /// switch re-installs an active suggestion after `refresh_placeholders` resets the input.
    pub(super) placeholder_language: creso_i18n::Language,
    _chat_search_events: Subscription,
    _prompt_events: Subscription,
    _prompt_changes: Subscription,
    speech_ui_sub: Subscription,
}

impl std::fmt::Debug for AgentPanelView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPanelView").finish_non_exhaustive()
    }
}

impl EventEmitter<AgentPanelEvent> for AgentPanelView {}

/// An empty view the registry's second timer notifies; see [`AgentPanelView::clock`].
///
/// A notified view marks the views around it dirty. It is not cached, so the panel around it is
/// rendered again rather than spliced, while the cached timeline beside it is reused.
pub(crate) struct ElapsedClock;

impl Render for ElapsedClock {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        creso_kit::div()
    }
}

impl AgentPanelView {
    fn new(
        state: AgentPanelState,
        workspace: ChatHandle,
        window_frame: Entity<WindowFrame>,
        services: ChatServices,
        dock_width: Rc<Cell<f32>>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let prompt_events = cx.subscribe_in(
            &state.prompt_input,
            window,
            |panel, input, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    let draft = input.read(cx).value();
                    if panel
                        .state
                        .expanded_skill_draft
                        .as_ref()
                        .is_some_and(|(_, expanded)| *expanded != draft)
                    {
                        panel.state.expanded_skill_draft = None;
                    }
                    if panel.state.skill_command_error.take().is_some() {
                        cx.notify();
                    }
                    if !draft.is_empty() && panel.state.chat_tip.take().is_some() {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                } => {
                    if let Some(session) = panel.active_agent_session_id(cx) {
                        cx.emit(AgentPanelEvent::SendPrompt(session));
                    }
                }
                _ => {}
            },
        );
        let prompt_changes = cx.observe(&state.prompt_input, |panel, input, cx| {
            panel.sync_skill_picker(&input, cx);
            panel.sync_composer_fill(&input, cx);
        });
        let speech_ui = SpeechUiSnapshot::from_state(state.speech_state.read(cx));
        let dictation_waveform = cx.new(|_| DictationWaveformView::new(state.speech_state.clone()));
        let speech_ui_sub = Self::observe_speech_ui(&state.speech_state, cx);
        let panel = cx.weak_entity();
        let timeline_view = cx.new(|_| TimelineView::new(panel.clone()));
        let clock = cx.new(|_| ElapsedClock);
        let tab_strip = cx.new(|_| ChatTabStripView::new(panel.clone()));
        let file_menu = cx.new(|cx| {
            FileMenuView::new(
                &state.prompt_input,
                panel.clone(),
                workspace.clone(),
                window,
                cx,
            )
        });
        let chat_search =
            cx.new(|cx| ChatSearchView::new(panel.clone(), workspace.clone(), window, cx));
        let chat_search_field = chat_search.read(cx).field();
        let chat_search_events = cx.subscribe(
            &chat_search,
            |panel, _, SearchActiveChanged(active): &SearchActiveChanged, cx| {
                panel.chat_search_active = *active;
                // The marker sits next to the field: the panel renders again and swaps the chat
                // list, while the cached timeline, which reads the panel, is reused.
                panel.chat_search_marker.update(cx, |_, cx| cx.notify());
            },
        );
        Self {
            state,
            workspace,
            window_frame,
            services,
            window_id: window.window_handle().window_id(),
            layout: None,
            dock_width,
            rail_peek: false,
            rail_archive_open: false,
            rail_scroll: super::fullscreen_rail::RailScroll::default(),
            speech_ui,
            dictation_waveform,
            timeline_view,
            clock,
            tab_strip,
            file_menu,
            usage_menu_focus: cx.focus_handle(),
            usage_refresh_pressed: std::rc::Rc::default(),
            stage_views: super::stage::StageViews::default(),
            chat_search,
            chat_search_field,
            chat_search_active: false,
            chat_search_marker: cx.new(|_| ElapsedClock),
            archive_preview: None,
            archive_preview_request: 0,
            hidden_notices: std::collections::HashSet::new(),
            composer_fill: super::prompt_suggestion::ComposerFill::Empty,
            placeholder_suggestion: None,
            placeholder_language: creso_i18n::Language::active(),
            _chat_search_events: chat_search_events,
            _prompt_events: prompt_events,
            _prompt_changes: prompt_changes,
            speech_ui_sub,
        }
    }

    fn observe_speech_ui(
        speech: &Entity<creso_kit::component::speech::SpeechState>,
        cx: &mut Context<'_, Self>,
    ) -> Subscription {
        cx.observe(speech, |panel, speech, cx| {
            let (next, changed) = speech_ui_after_notify(panel.speech_ui, speech.read(cx));
            if changed {
                panel.speech_ui = next;
                panel
                    .dictation_waveform
                    .update(cx, |waveform, cx| waveform.set_status(next.status, cx));
                cx.notify();
            }
        })
    }

    /// Rebinds waveform + status mirroring after the speech pipeline is rebuilt.
    pub(super) fn rebind_speech_ui(&mut self, cx: &mut Context<'_, Self>) {
        let speech = self.state.speech_state.clone();
        self.speech_ui = SpeechUiSnapshot::from_state(speech.read(cx));
        self.dictation_waveform.update(cx, |waveform, cx| {
            waveform.set_speech(speech.clone(), cx);
        });
        self.speech_ui_sub = Self::observe_speech_ui(&speech, cx);
    }

    pub const fn is_visible(&self) -> bool {
        self.layout.is_some()
    }

    /// The panel fills the window (the agent view) instead of the dock.
    pub(super) const fn is_fullscreen(&self) -> bool {
        matches!(self.layout, Some(AgentPanelLayout::Fullscreen { .. }))
    }

    /// The list of all projects, while the navigation shows it.
    pub(super) const fn overview(&self) -> Option<&AnyView> {
        match &self.layout {
            Some(
                AgentPanelLayout::Dock { overview, .. }
                | AgentPanelLayout::Fullscreen { overview, .. },
            ) => overview.as_ref(),
            None => None,
        }
    }

    /// Whether the conversation is on the screen, or would be with one.
    const fn shows_conversation(&self) -> bool {
        match &self.layout {
            Some(AgentPanelLayout::Dock { overview, .. }) => {
                overview.is_none() && !self.state.show_archive_drawer
            }
            Some(AgentPanelLayout::Fullscreen { .. }) => true,
            None => false,
        }
    }

    pub fn is_attached_to(&self, cwd: &std::path::Path) -> bool {
        self.state.attached_cwd.as_deref() == Some(cwd)
    }

    /// Whether the chat `chat_id` of `project` is on the screen, as far as this panel knows.
    pub fn shows_chat(&self, project: &std::path::Path, chat_id: &str) -> bool {
        self.shows_conversation()
            && self.is_attached_to(project)
            && self.state.active_chat_id.as_deref() == Some(chat_id)
    }

    /// The entity to notify when the elapsed and countdown labels advance.
    pub fn clock_id(&self) -> EntityId {
        self.clock.entity_id()
    }

    pub fn shows_live_elapsed(&self, cx: &App) -> bool {
        self.shows_conversation()
            && self
                .active_agent_session_id(cx)
                .and_then(|id| self.runtime(cx)?.chat(id))
                .is_some_and(|session| {
                    session.run_state.is_busy() && session.turn_started_at.is_some()
                })
    }

    pub fn shows_scheduled_prompts(&self, cx: &App) -> bool {
        self.is_visible()
            && self.runtime(cx).is_some_and(|project| {
                let mut chats = project.chats.iter();
                chats.any(|chat| !chat.scheduled_prompts.is_empty())
            })
    }

    pub fn status_badge(&self, cx: &App) -> AgentStatusBadge {
        self.runtime(cx)
            .map_or(AgentStatusBadge::Idle(0), |runtime| {
                AgentStatusBadge::new(
                    runtime.status_counts(self.state.chat_profiles(cx), SystemTime::now()),
                    runtime.visible_chats(self.state.chat_profiles(cx)).count(),
                )
            })
    }

    /// Takes over which chats of the project are open. A selection that is gone moves on to
    /// another chat.
    ///
    /// Nothing happens while the chats are loaded: after a crash of the chat manager they come back
    /// in a moment, and the window still shows the same one then.
    pub fn reconcile_visible_chats(&mut self, cx: &mut Context<'_, Self>) {
        let Some(project) = self.runtime(cx) else {
            return;
        };
        let is_loaded = project.load_state == StoreLoadState::Loaded;
        if !is_loaded && self.state.active_chat_id.is_some() {
            return;
        }
        let visible = project.visible_chats(self.state.chat_profiles(cx));
        // A chat that is being started has no id yet.
        let ids: Vec<String> = visible
            .filter(|chat| !chat.chat_id.is_empty())
            .map(|chat| chat.chat_id.clone())
            .collect();
        let queued: Vec<(String, u64)> = (self.state.ui_by_chat.iter())
            .filter_map(|(chat_id, ui)| Some((chat_id, ui.queue_edit.as_ref()?.id)))
            .filter(|(chat_id, id)| {
                let chat = project.chat_by_id(chat_id);
                chat.is_some_and(|chat| chat.prompt_queue.iter().all(|prompt| prompt.id != *id))
            })
            .map(|(chat_id, id)| (chat_id.clone(), id))
            .collect();
        // Somebody else removed or sent the message that is edited here.
        for (chat_id, id) in queued {
            if let Some(ui) = self.state.ui_by_chat.get_mut(&chat_id) {
                ui.queue_edit.take_if(|edit| edit.id == id);
            }
        }
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let before = self.state.active_chat_id.clone();
        self.state.reconcile_chats(&ids);
        if self.state.active_chat_id != before && self.state.has_unsent() {
            cx.emit(AgentPanelEvent::TakeBackDraft);
        }
        if is_loaded {
            // The saved chats are here, and it is none of them.
            self.state.wanted_chat = None;
        }
        self.read_shown_chat(cx);
    }

    /// Lets the chat logic send the transcript of the chat this window shows. A hidden panel needs
    /// no other than it had.
    pub(super) fn read_shown_chat(&self, cx: &mut App) {
        let project = self.state.attached_cwd.as_deref();
        let chat = self.state.active_chat_id.as_deref();
        if let Some((project, chat)) = project.zip(chat).filter(|_| self.is_visible()) {
            chats::show(self.window_id, project, chat, cx);
        }
    }

    /// Whether messages can be planned for a later time.
    pub(super) fn plans_messages(&self, cx: &App) -> bool {
        let here = self.state.config.planned_messages_enabled;
        self.state.plans_messages(here, cx)
    }

    pub(super) fn workspace_listener<E: ?Sized>(
        &self,
        listener: impl Fn(&mut Chat, &E, &mut Window, &mut ChatContext<'_>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        self.workspace.listener(listener)
    }

    pub(super) fn runtime<'a>(&self, cx: &'a App) -> Option<&'a ProjectCopy> {
        chats::project(self.state.attached_cwd.as_deref()?, cx)
    }

    pub(super) fn visible_agent_sessions<'a>(&'a self, cx: &'a App) -> Vec<&'a ChatCopy> {
        self.runtime(cx).map_or_else(Vec::new, |runtime| {
            runtime
                .visible_chats(self.state.chat_profiles(cx))
                .collect()
        })
    }

    pub(super) fn visible_archived_chats<'a>(&'a self, cx: &'a App) -> Vec<&'a ArchivedChat> {
        self.runtime(cx).map_or_else(Vec::new, |runtime| {
            runtime
                .visible_archived_chats(self.state.chat_profiles(cx))
                .collect()
        })
    }

    /// The chat the timeline shows: an open archive preview, else the active chat.
    pub(super) fn timeline_session_id(&self, cx: &App) -> Option<ChatKey> {
        self.archive_preview
            .as_ref()
            .map(|preview| preview.session.chat_key)
            .or_else(|| self.active_agent_session_id(cx))
    }

    pub(super) fn active_agent_session_id(&self, cx: &App) -> Option<ChatKey> {
        let chat_id = self.state.active_chat_id.as_deref()?;
        self.runtime(cx)?
            .chat_by_id(chat_id)
            .filter(|session| {
                let profiles = self.state.chat_profiles(cx);
                profiles.is_provider_enabled(session.provider)
            })
            .map(|session| session.chat_key)
    }

    pub(super) fn agent_session_ref<'a>(
        &'a self,
        chat_key: ChatKey,
        cx: &'a App,
    ) -> Option<AgentSessionRef<'a>> {
        let state = match &self.archive_preview {
            Some(preview) if preview.session.chat_key == chat_key => &preview.session,
            _ => self.runtime(cx)?.chat(chat_key)?,
        };
        let ui = self.state.ui_by_chat.get(&state.chat_id)?;
        Some(AgentSessionRef { state, ui })
    }

    pub(super) fn is_cli_installed(&self, provider: ProviderId, cx: &App) -> bool {
        self.state.place(cx).is_installed(provider)
    }

    /// Whether the panel offers to install CLIs: no enabled CLI is installed, and the enabled
    /// providers were detected (it never claims an installed CLI is missing).
    pub(super) fn shows_cli_onboarding(&self, cx: &App) -> bool {
        !self.state.is_away()
            && chats::clis(cx).is_some_and(|cli| {
                !cli.any_enabled_installed(&self.state.profiles)
                    && cli.enabled_known(&self.state.profiles)
            })
    }
}

impl Render for AgentPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("AgentPanelView");
        if self.layout.is_some() {
            self.sync_prompt_placeholder(window, cx);
        }
        match &self.layout {
            Some(AgentPanelLayout::Dock {
                window_fullscreen, ..
            }) => self
                .render_agent_dock(*window_fullscreen, window.rem_size(), cx)
                .into_any_element(),
            Some(AgentPanelLayout::Fullscreen { corners, .. }) => self
                .render_agent_fullscreen_view(*corners, window.rem_size(), cx)
                .into_any_element(),
            None => creso_kit::div().into_any_element(),
        }
    }
}

impl Chat {
    pub fn sync_agent_panel_config(&self, cx: &mut ChatContext<'_>) {
        let next = self.config().into();
        self.panel().update(cx, |panel, cx| {
            if panel.state.config != next {
                let close_menus = !next.file_mentions.opens_menu();
                let new_width = panel.state.config.areas.chat_width != next.areas.chat_width;
                panel.state.config = next;
                panel
                    .stage_views
                    .close_areas_turned_off(panel.state.config.areas);
                if new_width {
                    for ui in panel.state.ui_by_chat.values() {
                        ui.timeline.remeasure();
                    }
                }
                if close_menus {
                    panel.close_file_menus(cx);
                }
                cx.notify();
            }
        });
    }

    pub fn create_agent_panel(
        config: &AppConfig,
        chat_window: &ChatWindowState,
        window_frame: &Entity<WindowFrame>,
        services: ChatServices,
        subscriptions: &mut Vec<creso_kit::Subscription>,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) -> Entity<AgentPanelView> {
        let state = AgentPanelState::new(config, window, cx);
        let workspace = cx.handle();
        let dock_width = chat_window.dock_width.clone();
        let window_frame = window_frame.clone();
        let panel = cx.new(|cx| {
            AgentPanelView::new(
                state,
                workspace,
                window_frame,
                services,
                dock_width,
                window,
                cx,
            )
        });
        subscriptions.push(cx.subscribe_in(
            &panel,
            window,
            |this, _, event: &AgentPanelEvent, window, cx| match event {
                AgentPanelEvent::OpenFile(path) => {
                    this.open_agent_edited_file_in_editor(path.clone(), window, cx);
                }
                AgentPanelEvent::OpenGitDiff(path) => {
                    this.open_agent_edited_file_diff(path.clone(), window, cx);
                }
                AgentPanelEvent::RefreshChangedFiles => {
                    this.refresh_active_chat_changed_files_stats(false, window, cx);
                }
                AgentPanelEvent::SendPrompt(session) => {
                    this.send_agent_prompt(*session, false, window, cx);
                }
                AgentPanelEvent::ToggleFullscreen => this.switch_workspace_view(window, cx),
                AgentPanelEvent::TakeBackDraft => this.restore_draft(window, cx),
            },
        ));
        panel
    }

    /// `dock_width` is the width the dock gets in this frame, in pixels.
    pub fn mount_agent_panel(
        &mut self,
        layout: Option<AgentPanelLayout>,
        dock_width: f32,
        cx: &mut ChatContext<'_>,
    ) {
        self.chat_window().dock_width.set(dock_width);
        if self.chat_window().layout != layout {
            let placement_changed = !matches!(
                (&self.chat_window().layout, &layout),
                (
                    Some(AgentPanelLayout::Fullscreen { .. }),
                    Some(AgentPanelLayout::Fullscreen { .. })
                )
            );
            self.chat_window_mut().layout.clone_from(&layout);
            let panel = self.panel().clone();
            cx.defer(move |cx| {
                if placement_changed && layout.is_some() {
                    // The panel lists providers and their install state.
                    chats::detect_clis(false, cx);
                }
                panel.update(cx, |panel, cx| {
                    panel.layout = layout;
                    if placement_changed {
                        panel.read_shown_chat(cx);
                    }
                    cx.notify();
                });
            });
        }
    }
}

/// The status bar displays approvals before working turns, then chats that only work in the
/// background, then the open chat count.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AgentStatusBadge {
    Idle(usize),
    Background(usize),
    Working(usize),
    Approval(usize),
}

impl AgentStatusBadge {
    const fn new(counts: StatusCounts, chats: usize) -> Self {
        if counts.approvals > 0 {
            Self::Approval(counts.approvals)
        } else if counts.working > 0 {
            Self::Working(counts.working)
        } else if counts.background > 0 {
            Self::Background(counts.background)
        } else {
            Self::Idle(chats)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AgentStatusBadge, StatusCounts};

    #[test]
    fn badge_shows_the_most_urgent_status() {
        let badge = |approvals, working, background| {
            let counts = StatusCounts {
                approvals,
                working,
                background,
            };
            AgentStatusBadge::new(counts, 3)
        };
        assert_eq!(badge(2, 1, 1), AgentStatusBadge::Approval(2));
        assert_eq!(badge(0, 1, 2), AgentStatusBadge::Working(1));
        assert_eq!(badge(0, 0, 2), AgentStatusBadge::Background(2));
        assert_eq!(badge(0, 0, 0), AgentStatusBadge::Idle(3));
    }
}
