//! Search across the project's agent chats, active and archived, from a field above the chat
//! list (fullscreen sidebar and archive drawer).
//!
//! Nothing runs until the user types: the field and the result list are their own views, so
//! typing notifies neither the panel nor the chat timeline. A search reads archived transcripts
//! on the background executor in small batches, shows hits as each batch finishes, and drops
//! the text afterwards. Typing on replaces the task, which cancels the previous run.

mod hits;
#[cfg(all(test, not(target_os = "linux")))]
mod perf_support;

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use creso_agents::{ArchivedChat, ChatSearchQuery, ProviderId, Snippet};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, StyledText, Subscription, Task,
    WeakEntity, Window, div, px, rems,
};
use jiff::ZonedDateTime;

use self::hits::{ActiveChatSource, ChatSearchHit, search_active, search_archived};
use super::AgentPanelView;
use super::archive_preview::open_chat_search_hit;
use crate::actions::DismissModal;
use crate::agent_registry::open_order::newest_first;
use crate::clock_format::day_and_time_label;
use crate::workspace::CresoWorkspace;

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
}

/// The result list. Notifies only itself while results come in.
pub(super) struct ChatSearchView {
    panel: WeakEntity<AgentPanelView>,
    workspace: WeakEntity<CresoWorkspace>,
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
        workspace: WeakEntity<CresoWorkspace>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search chats")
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

    /// Runs the current query again, for the chats of a newly attached project.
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

    /// Replaces any running search. Old hits stay until the new run starts after the pause.
    fn start(&mut self, query: ChatSearchQuery, cx: &mut Context<'_, Self>) {
        let Some(sources) = self.collect_sources(cx) else {
            self.task = None;
            self.hits.clear();
            self.status = SearchStatus::Done;
            cx.notify();
            return;
        };
        if self.status != SearchStatus::Running {
            self.status = SearchStatus::Running;
            cx.notify();
        }
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let started = this.update(cx, |view, cx| {
                view.hits.clear();
                cx.notify();
            });
            if started.is_err() {
                return;
            }
            let SearchSources {
                cwd,
                active,
                archived,
            } = sources;
            let active_query = query.clone();
            let found = cx
                .background_executor()
                .spawn(async move { search_active(&active_query, &active) })
                .await;
            if this.update(cx, |view, cx| view.push(found, cx)).is_err() {
                return;
            }
            for batch in archived.chunks(ARCHIVE_BATCH) {
                let (batch, batch_query, batch_cwd) = (batch.to_vec(), query.clone(), cwd.clone());
                let found = cx
                    .background_executor()
                    .spawn(async move {
                        search_archived(&batch_query, &batch, |entry| {
                            entry.load_search_text_for_workspace(&batch_cwd)
                        })
                    })
                    .await;
                if this.update(cx, |view, cx| view.push(found, cx)).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |view, cx| {
                view.status = SearchStatus::Done;
                cx.notify();
            });
        }));
    }

    /// Takes the project's visible chats: active ones in sidebar order (their messages shared,
    /// not copied) and archive metadata. No archived messages are loaded here.
    fn collect_sources(&mut self, cx: &App) -> Option<SearchSources> {
        let panel = self.panel.upgrade()?;
        let panel = panel.read(cx);
        let cwd = panel.state.attached_cwd.clone()?;
        let runtime = panel.runtime(cx)?;
        self.twelve_hour = panel.state.config.twelve_hour_clock;
        let saved = runtime.chat_store.active_chats();
        let active = newest_first(panel.visible_agent_sessions(cx), |session| {
            session.opened_at_ms
        })
        .into_iter()
        .map(|session| ActiveChatSource {
            chat_id: session.chat_id.clone(),
            title: session.title.clone(),
            provider: session.provider,
            updated_at_secs: saved
                .iter()
                .find(|chat| chat.id == session.chat_id)
                .map_or(session.opened_at_ms / 1000, |chat| chat.updated_at_secs),
            messages: session.messages.clone(),
        })
        .collect();
        let archived = panel
            .visible_archived_chats(cx)
            .into_iter()
            .cloned()
            .collect();
        Some(SearchSources {
            cwd,
            active,
            archived,
        })
    }

    fn push(&mut self, found: Vec<ChatSearchHit>, cx: &mut Context<'_, Self>) {
        if found.is_empty() {
            return;
        }
        let now = ZonedDateTime::now();
        self.hits.extend(found.into_iter().map(|hit| HitRow {
            date: day_and_time_label(hit.updated_at_secs, &now, self.twelve_hour).into(),
            hit,
        }));
        cx.notify();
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
                    .child("Archived"),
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
        let _ = write!(label, " · {matching_messages} messages");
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
            (SearchStatus::Running, true) => Some("Searching chats…"),
            (SearchStatus::Done, true) => Some("No chats match."),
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
                    .child("Searching archive…"),
            );
        }
        list
    }
}

impl AgentPanelView {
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
