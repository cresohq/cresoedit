//! Search across the project's agent chats, active and archived, from a field above the chat
//! list (fullscreen sidebar and archive drawer).
//!
//! Nothing runs until the user types: the field and the result list are their own views, so
//! typing notifies neither the panel nor the chat timeline. A search reads archived transcripts
//! on the background executor in small batches, shows hits as each batch finishes, and drops
//! the text afterwards. Typing on replaces the task, which cancels the previous run.

#[cfg(all(feature = "test-support", not(target_os = "linux")))]
mod perf_support;
mod readiness;

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_channel::Receiver;
use creso_agents::chat_search::{ActiveChatSource, ChatSearchHit, search_active, search_archived};
use creso_agents::{ArchivedChat, ChatSearchQuery, ProviderId, SearchMessage, Snippet};
use creso_chats_client::away::is_away;
use creso_kit::component::input::{Input, InputEvent, InputState};
use creso_kit::component::{ActiveTheme, Sizable as _};
use creso_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, StyledText, Subscription, Task,
    WeakEntity, Window, div, px, rems,
};
use jiff::ZonedDateTime;

use self::readiness::Readiness;
use super::AgentPanelView;
use super::archive_preview::open_chat_search_hit;
use crate::ChatHandle;
use creso_chats_client::project::newest_first;
use creso_chats_client::protocol::{Answer, Command, Transcript};
use creso_ui_agents::chats::{self, Answered};
use creso_ui_shared::actions::DismissModal;
use creso_ui_shared::clock_format::day_and_time_label;

/// Pause after a keystroke before searching, so fast typing starts one search.
const DEBOUNCE: Duration = Duration::from_millis(150);
/// Archived chats read per background batch; hits show after each batch.
const ARCHIVE_BATCH: usize = 8;

/// Which result the user opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatSearchTarget {
    pub(crate) chat_id: String,
    pub(crate) archived: bool,
    /// The matching message in the chat's timeline; `None` when only the title matched.
    pub(crate) message_index: Option<usize>,
}

/// Emitted when the field turns from empty to non-empty or back, so the panel swaps its chat
/// list for the results (and back) without listening to every keystroke.
pub(super) struct SearchActiveChanged(pub(super) bool);

/// The search field. Its own cached view: typing and the caret blink only render this.
pub(super) struct ChatSearchFieldView {
    pub(super) input: Entity<InputState>,
}

impl Render for ChatSearchFieldView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        let input = self.input.clone();
        // The cached slot has a fixed height: fill it.
        div()
            .size_full()
            .flex()
            .items_center()
            // The app binds `escape` to `DismissModal`, which wins over the input's own `Escape`.
            .capture_action(move |_: &DismissModal, window, cx| {
                if !input.read(cx).value().is_empty() {
                    cx.stop_propagation();
                    input.update(cx, |input, cx| input.clean(window, cx));
                }
            })
            .child(Input::new(&self.input).small().cleanable(true))
    }
}

impl ChatSearchFieldView {
    /// The slot the panel gives the field.
    pub(super) fn slot_style() -> StyleRefinement {
        StyleRefinement::default()
            .w_full()
            .h(rems(1.75))
            .flex_shrink_0()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchStatus {
    Idle,
    Running,
    Done,
}

/// A hit with its date label, formatted when it arrived.
struct HitRow {
    hit: ChatSearchHit,
    date: SharedString,
}

/// Chats read by one search run.
struct SearchSources {
    cwd: PathBuf,
    active: Vec<ActiveChatSource>,
    archived: Vec<ArchivedChat>,
    /// The transcripts of the active chats, which the chat logic is asked for.
    transcripts: Receiver<Answered>,
}

/// Puts what the chat logic knows about the active chats into them.
fn add_transcripts(active: &mut [ActiveChatSource], read: Vec<Transcript>) {
    for transcript in read {
        let mut chats = active.iter_mut();
        if let Some(chat) = chats.find(|chat| chat.chat_id == transcript.chat_id) {
            chat.messages = transcript.messages;
            if let Some(updated) = transcript.updated_at_secs {
                chat.updated_at_secs = updated;
            }
        }
    }
}

/// The text of an archived chat of another computer, which sent what is in it.
fn text_of(chat: &ArchivedChat, read: &[Transcript]) -> Vec<SearchMessage> {
    let transcript = read.iter().find(|read| read.chat_id == chat.id);
    let messages = transcript.into_iter().flat_map(|read| &read.messages);
    let messages = messages.map(|message| SearchMessage {
        role: message.role,
        text: message.text.clone(),
    });
    messages.collect()
}

/// The result list. Notifies only itself while results come in.
pub(super) struct ChatSearchView {
    panel: WeakEntity<AgentPanelView>,
    workspace: ChatHandle,
    field: Entity<ChatSearchFieldView>,
    /// The trimmed text of the field the results belong to.
    query: String,
    hits: Vec<HitRow>,
    status: SearchStatus,
    twelve_hour: bool,
    task: Option<Task<()>>,
    _input_events: Subscription,
}

impl EventEmitter<SearchActiveChanged> for ChatSearchView {}

impl ChatSearchView {
    pub(super) fn new(
        panel: WeakEntity<AgentPanelView>,
        workspace: ChatHandle,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .localized_placeholder(|| tr!("agents.chat_search.search_chats"), window, cx)
                .clean_on_escape()
        });
        let input_events = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value().trim().to_owned();
                this.set_query(text, cx);
            }
        });
        let field = cx.new(|_| ChatSearchFieldView { input });
        Self {
            panel,
            workspace,
            field,
            query: String::new(),
            hits: Vec::new(),
            status: SearchStatus::Idle,
            twelve_hour: false,
            task: None,
            _input_events: input_events,
        }
    }

    pub(super) fn field(&self) -> Entity<ChatSearchFieldView> {
        self.field.clone()
    }

    /// The slot the panel gives the result list: the rest of the column.
    pub(super) fn slot_style() -> StyleRefinement {
        StyleRefinement::default()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
    }

    /// Runs the current query again, for the chats of a newly attached or just loaded project.
    /// Does nothing while the field is empty.
    pub(super) fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(query) = ChatSearchQuery::parse(&self.query) {
            self.start(query, cx);
        }
    }

    fn set_query(&mut self, text: String, cx: &mut Context<'_, Self>) {
        if text == self.query {
            return;
        }
        let was_active = !self.query.is_empty();
        self.query = text;
        let active = !self.query.is_empty();
        if active != was_active {
            cx.emit(SearchActiveChanged(active));
        }
        if let Some(query) = ChatSearchQuery::parse(&self.query) {
            self.start(query, cx);
        } else {
            self.task = None;
            self.hits.clear();
            self.status = SearchStatus::Idle;
            cx.notify();
        }
    }

    /// Replaces any running search. Old hits stay until the new run starts after the pause; the
    /// run reads the chats the panel shows at that moment.
    fn start(&mut self, query: ChatSearchQuery, cx: &mut Context<'_, Self>) {
        if self.status != SearchStatus::Running {
            self.status = SearchStatus::Running;
            cx.notify();
        }
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let Ok(Some(sources)) = this.update(cx, Self::begin_run) else {
                return;
            };
            let SearchSources {
                cwd,
                mut active,
                archived,
                transcripts,
            } = sources;
            // Without an answer the titles are searched.
            if let Ok(Ok(Answer::Transcripts(read))) = transcripts.recv().await {
                add_transcripts(&mut active, read);
            }
            let active_query = query.clone();
            let found = cx
                .background_executor()
                .spawn(async move { search_active(&active_query, &active).collect() })
                .await;
            if !this
                .update(cx, |view, cx| view.push(&cwd, found, cx))
                .unwrap_or(false)
            {
                return;
            }
            for batch in archived.chunks(ARCHIVE_BATCH) {
                let (batch, batch_query) = (batch.to_vec(), query.clone());
                let read = if is_away(&cwd) {
                    let project = cwd.clone();
                    let chats = batch.iter().map(|chat| chat.id.clone()).collect();
                    let command = Command::Transcripts { project, chats };
                    let answer = cx.update(|cx| chats::answer(command, cx)).recv().await;
                    match answer {
                        Ok(Ok(Answer::Transcripts(read))) => Some(read),
                        // The titles are searched.
                        _ => Some(Vec::new()),
                    }
                } else {
                    None
                };
                let found = cx
                    .background_executor()
                    .spawn(async move {
                        search_archived(&batch_query, &batch, |chat| {
                            read.as_ref().map_or_else(
                                || chat.load_search_text(),
                                |read| Ok(text_of(chat, read)),
                            )
                        })
                        .collect()
                    })
                    .await;
                if !this
                    .update(cx, |view, cx| view.push(&cwd, found, cx))
                    .unwrap_or(false)
                {
                    return;
                }
            }
            let _ = this.update(cx, |view, cx| {
                view.status = SearchStatus::Done;
                cx.notify();
            });
        }));
    }

    /// Clears the old hits when the pause ends and takes the chats to search, or `None` when
    /// there are none to search yet.
    fn begin_run(&mut self, cx: &mut Context<'_, Self>) -> Option<SearchSources> {
        self.hits.clear();
        cx.notify();
        let load_state = self
            .panel
            .upgrade()
            .and_then(|panel| panel.read(cx).runtime(cx).map(|runtime| runtime.load_state));
        match Readiness::of(load_state) {
            Readiness::Ready => {
                let sources = self.collect_sources(cx);
                if sources.is_some() {
                    return sources;
                }
            }
            // Stays "Searching chats…": the store's load runs the search again.
            Readiness::Loading => return None,
            Readiness::NoProject => {}
        }
        self.status = SearchStatus::Done;
        None
    }

    /// Takes the project's visible chats: active ones in sidebar order, whose messages the chat
    /// logic is asked for (they are shared, not copied), and archive metadata. No archived
    /// messages are loaded here.
    fn collect_sources(&mut self, cx: &mut App) -> Option<SearchSources> {
        let panel = self.panel.upgrade()?;
        let panel = panel.read(cx);
        let cwd = panel.state.attached_cwd.clone()?;
        self.twelve_hour = panel.state.config.twelve_hour_clock;
        let active: Vec<ActiveChatSource> =
            newest_first(panel.visible_agent_sessions(cx), |session| {
                session.opened_at_ms
            })
            .into_iter()
            .map(|session| ActiveChatSource {
                chat_id: session.chat_id.clone(),
                title: session.title.clone(),
                provider: session.provider,
                updated_at_secs: session.opened_at_ms / 1000,
                messages: Vec::new(),
            })
            .collect();
        let archived = panel
            .visible_archived_chats(cx)
            .into_iter()
            .cloned()
            .collect();
        let command = Command::Transcripts {
            project: cwd.clone(),
            chats: active.iter().map(|chat| chat.chat_id.clone()).collect(),
        };
        Some(SearchSources {
            cwd,
            active,
            archived,
            transcripts: chats::answer(command, cx),
        })
    }

    /// Shows hits a run found in the project at `run_cwd`. Returns `false`, showing nothing,
    /// when the panel has moved to another project since the run started.
    fn push(
        &mut self,
        run_cwd: &Path,
        found: Vec<ChatSearchHit>,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let current = self
            .panel
            .upgrade()
            .is_some_and(|panel| panel.read(cx).is_attached_to(run_cwd));
        if !current {
            return false;
        }
        if found.is_empty() {
            return true;
        }
        let now = ZonedDateTime::now();
        self.hits.extend(found.into_iter().map(|hit| HitRow {
            date: day_and_time_label(hit.updated_at_secs, &now, self.twelve_hour).into(),
            hit,
        }));
        cx.notify();
        true
    }

    fn render_hit(&self, index: usize, row: &HitRow, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let hover_bg = theme.secondary_hover;
        let hit = &row.hit;
        let target = ChatSearchTarget {
            chat_id: hit.chat_id.clone(),
            archived: hit.archived,
            message_index: hit.found.message_index,
        };
        let workspace = self.workspace.clone();
        let mut title_row = div().flex().flex_row().items_center().gap_1().child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .truncate()
                .child(hit.title.clone()),
        );
        if hit.archived {
            title_row = title_row.child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .rounded_sm()
                    .bg(theme.secondary)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("agents.chat_search.archived")),
            );
        }
        div()
            .id(("chat-search-hit", index))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1p5()
            .rounded_sm()
            .bg(theme.secondary.opacity(0.5))
            .cursor_pointer()
            .hover(move |row| row.bg(hover_bg))
            .on_click(move |_, window, cx| {
                let _ =
                    workspace.update(cx, |ws, cx| open_chat_search_hit(ws, &target, window, cx));
            })
            .child(title_row)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(meta_label(
                        hit.provider,
                        &row.date,
                        hit.found.matching_messages,
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.foreground.opacity(0.85))
                    .child(snippet_text(&hit.found.snippet, cx)),
            )
            .into_any_element()
    }
}

/// `Codex · Today 14:32 · 3 messages`.
fn meta_label(provider: ProviderId, date: &str, matching_messages: usize) -> String {
    let mut label = String::from(provider.display_name());
    if !date.is_empty() {
        label.push_str(" · ");
        label.push_str(date);
    }
    if matching_messages > 1 {
        label.push_str(" · ");
        label.push_str(&tr_n!("agents.chat_search.messages", matching_messages));
    }
    label
}

fn snippet_text(snippet: &Snippet, cx: &App) -> StyledText {
    let theme = cx.theme();
    let mark = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        color: Some(theme.foreground),
        background_color: Some(theme.primary.opacity(0.25)),
        ..HighlightStyle::default()
    };
    StyledText::new(snippet.text.clone())
        .with_highlights(snippet.marks.iter().map(|range| (range.clone(), mark)))
}

impl Render for ChatSearchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("ChatSearchView");
        let muted = cx.theme().muted_foreground;
        // A cached view's root fills its slot itself.
        let mut list = div()
            .id("agent-chat-search-results")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .gap_1();
        let status = match (self.status, self.hits.is_empty()) {
            (SearchStatus::Running, true) => Some(tr!("agents.chat_search.searching_chats")),
            (SearchStatus::Done, true) => Some(tr!("agents.chat_search.no_chats_match")),
            _ => None,
        };
        if let Some(status) = status {
            list = list.child(div().py_3().text_xs().text_color(muted).child(status));
        }
        let cx: &App = cx;
        for (index, row) in self.hits.iter().enumerate() {
            list = list.child(self.render_hit(index, row, cx));
        }
        if self.status == SearchStatus::Running && !self.hits.is_empty() {
            list = list.child(
                div()
                    .py_1()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("agents.chat_search.searching_archive")),
            );
        }
        list
    }
}

impl AgentPanelView {
    /// Runs an open chat search again, for example after chats were archived, restored, or
    /// deleted. Updates only the result list, and does nothing while the field is empty.
    pub fn refresh_chat_search(panel: &Entity<Self>, cx: &mut App) {
        let search = panel.read(cx).chat_search.clone();
        search.update(cx, ChatSearchView::refresh);
    }

    /// The search field above a chat list.
    pub(super) fn render_chat_search_field(&self) -> AnyElement {
        div()
            .relative()
            .flex_shrink_0()
            .w_full()
            // Out of the flow: only here so turning the search on or off renders the panel.
            .child(div().absolute().child(self.chat_search_marker.clone()))
            .child(
                self.chat_search_field
                    .clone()
                    .cached(ChatSearchFieldView::slot_style()),
            )
            .into_any_element()
    }

    /// The results in place of the chat list while the field holds a query.
    pub(super) fn render_chat_search_results(&self) -> AnyElement {
        self.chat_search
            .clone()
            .cached(ChatSearchView::slot_style())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::meta_label;
    use creso_agents::ProviderId;

    #[test]
    fn meta_label_counts_only_several_matching_messages() {
        assert_eq!(
            meta_label(ProviderId::Codex, "Today 14:32", 1),
            "Codex · Today 14:32"
        );
        assert_eq!(
            meta_label(ProviderId::Codex, "Today 14:32", 3),
            "Codex · Today 14:32 · 3 messages"
        );
        assert_eq!(meta_label(ProviderId::Codex, "", 0), "Codex");
    }
}
