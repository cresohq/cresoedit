//! Find in the terminal: a find bar over the active tab that searches its scrollback.
//!
//! Closed, it costs nothing. Open, each search captures the tab's text and matches it on the
//! background executor; while output streams, the poller refreshes the matches at most every
//! [`REFRESH_DELAY`].

mod history;
mod matches;

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::sync::Arc;
use std::time::Duration;

use creso_kit::component::ActiveTheme as _;
use creso_kit::component::input::{InputEvent, InputState, MoveDown, MoveUp};
use creso_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    div, rems,
};
use creso_terminal::{TerminalMatch, TerminalSession, TerminalText, find_matches};

use super::TerminalView;
use creso_ui_shared::actions::{
    CloseFileFind, CycleFindField, DismissModal, FindInTerminal, ToggleSearchMatchCase,
};
use creso_ui_shared::file_find::{FindRow, render_find_row};
use creso_ui_shared::input_history::FieldHistoryCursor;
use matches::FindMatches;
pub(super) use matches::RowHit;

/// `FileFind` brings Escape and the Match case key of every find bar; [`TERMINAL_FIND_CONTEXT`](creso_ui_shared::actions::TERMINAL_FIND_CONTEXT)
/// keeps the Find in Terminal key working inside the bar.
const FIND_BAR_CONTEXT: &str = "FileFind TerminalFind";

/// How often new output may search the text again while the bar is open.
const REFRESH_DELAY: Duration = Duration::from_millis(250);

/// The open find bar.
pub(super) struct TerminalFind {
    query: Entity<InputState>,
    /// The query as last typed, so the poller can check it without reading the input.
    query_text: String,
    match_case: bool,
    matches: FindMatches,
    /// Text of the last search, reused while the tab shows no change.
    text: Option<(u64, Arc<TerminalText>)>,
    /// The scheduled or running search; replacing it cancels the old one.
    search: Option<Task<()>>,
    /// Up/Down browse state of the query field (the entries live in the view).
    history_cursor: FieldHistoryCursor,
    _subscription: Subscription,
}

/// What a finished search hands back to the view.
struct SearchResult {
    tab_id: u64,
    text: Arc<TerminalText>,
    matches: Vec<TerminalMatch>,
}

impl TerminalView {
    /// Opens the find bar on the active tab (or selects its query again) and focuses it.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.active_tab().is_none() {
            return;
        }
        let find = self.find.take().unwrap_or_else(|| {
            let query = cx.new(|cx| {
                InputState::new(window, cx).localized_placeholder(
                    || tr!("terminal.find.find"),
                    window,
                    cx,
                )
            });
            let subscription = cx.subscribe_in(
                &query,
                window,
                |this, input, event: &InputEvent, _window, cx| match event {
                    InputEvent::Change => {
                        let value = input.read(cx).value().to_string();
                        if let Some(find) = this.find.as_mut() {
                            find.query_text = value;
                        }
                        this.abandon_find_browse();
                        this.start_find_search(true, None, cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { shift, .. } => this.step_find(!shift, cx),
                    _ => {}
                },
            );
            TerminalFind {
                query,
                query_text: String::new(),
                match_case: false,
                matches: FindMatches::default(),
                text: None,
                search: None,
                history_cursor: FieldHistoryCursor::default(),
                _subscription: subscription,
            }
        });
        // Like Find in File: a selection on one line becomes the query.
        let selected = self.selected_text().filter(|text| !text.contains('\n'));
        let query = find.query.update(cx, |input, cx| {
            if let Some(selected) = selected.clone() {
                input.set_value(selected, window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
            input.value().to_string()
        });
        let changed = selected.is_some() && query != find.query_text;
        self.find = Some(find);
        if changed {
            if let Some(find) = self.find.as_mut() {
                find.query_text = query;
            }
            self.start_find_search(true, None, cx);
        }
        cx.notify();
    }

    /// Closes the find bar (remembering its query) and gives the focus back to the terminal.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.remember_find_query(cx);
        if self.find.take().is_some() {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn on_find_in_terminal(
        &mut self,
        _: &FindInTerminal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.open_find(window, cx);
    }

    fn toggle_find_match_case(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(find) = self.find.as_mut() {
            find.match_case = !find.match_case;
            self.start_find_search(true, None, cx);
            cx.notify();
        }
    }

    /// Whether the poller should search again: the bar is open with a query, no search is
    /// pending, and the active tab changed or printed something since the last search.
    pub(super) fn find_refresh_due(&self) -> bool {
        let Some(find) = self.find.as_ref() else {
            return false;
        };
        if find.query_text.is_empty() || find.search.is_some() {
            return false;
        }
        self.active_tab()
            .is_some_and(|tab| !find.matches.is_current(tab.id, tab.session.revision()))
    }

    /// Searches again after new output (throttled) or right away after a tab switch. Neither
    /// scrolls the terminal.
    pub(super) fn refresh_find(&mut self, cx: &Context<'_, Self>) {
        let same_tab = self
            .active_tab_id
            .zip(self.find.as_ref())
            .is_some_and(|(tab_id, find)| find.matches.is_for_tab(tab_id));
        let delay = same_tab.then_some(REFRESH_DELAY);
        self.start_find_search(false, delay, cx);
    }

    /// Drops the matches of output that was just cleared away and searches the tab again right
    /// away, so no stale highlight lands on the rows that remain. Does nothing while closed.
    pub(super) fn restart_find_after_clear(&mut self, cx: &Context<'_, Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.matches.clear();
        find.text = None;
        find.search = None;
        self.start_find_search(false, None, cx);
    }

    /// Searches the active tab for the query on the background executor, after `delay`.
    /// With `reveal`, the current match is picked near the viewport and scrolled into view.
    fn start_find_search(&mut self, reveal: bool, delay: Option<Duration>, cx: &Context<'_, Self>) {
        let Some((tab_id, session)) = self
            .active_tab()
            .map(|tab| (tab.id, Arc::clone(&tab.session)))
        else {
            return;
        };
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if find.query_text.is_empty() {
            find.search = None;
            find.matches.clear();
            return;
        }
        let query = find.query_text.clone();
        let match_case = find.match_case;
        let cached = find
            .text
            .as_ref()
            .filter(|(cached_tab, _)| *cached_tab == tab_id)
            .map(|(_, text)| Arc::clone(text));
        find.search = Some(cx.spawn(async move |this, cx| {
            if let Some(delay) = delay {
                cx.background_executor().timer(delay).await;
            }
            let result = cx
                .background_executor()
                .spawn(async move { search_session(tab_id, &session, cached, &query, match_case) })
                .await;
            let _ = this.update(cx, |view, cx| view.apply_find_result(result, reveal, cx));
        }));
    }

    fn apply_find_result(
        &mut self,
        result: SearchResult,
        reveal: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let viewport = self.active_frame().map(|frame| {
            let snap = &frame.snapshot;
            let top = snap.scrollback_len.saturating_sub(snap.scrollback_offset);
            top + usize::from(snap.num_rows).saturating_sub(1)
        });
        let active = self.active_tab_id == Some(result.tab_id);
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.search = None;
        if !active {
            return;
        }
        let pick_near = reveal.then(|| viewport.unwrap_or(usize::MAX));
        find.matches.replace(
            result.tab_id,
            result.text.revision,
            result.matches,
            pick_near,
        );
        find.text = Some((result.tab_id, result.text));
        if reveal {
            self.reveal_current_match();
        }
        cx.notify();
    }

    /// Moves to the next or previous match and scrolls it into view.
    fn step_find(&mut self, forward: bool, cx: &mut Context<'_, Self>) {
        self.remember_find_query(cx);
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if find.matches.step(forward).is_some() {
            self.reveal_current_match();
            cx.notify();
        }
    }

    /// Scrolls the active tab so the current match is visible.
    fn reveal_current_match(&self) {
        let Some(row) = self
            .find
            .as_ref()
            .and_then(|find| find.matches.current_match())
            .map(|hit| hit.start.row)
        else {
            return;
        };
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (scrollback_len, num_rows, offset) = match tab.frame.as_ref() {
            Some(frame) => (
                frame.snapshot.scrollback_len,
                frame.snapshot.num_rows,
                frame.snapshot.scrollback_offset,
            ),
            None => return,
        };
        let target = creso_terminal::scroll_offset_to_reveal(row, scrollback_len, num_rows, offset);
        if target != offset {
            tab.session.scroll_to(target);
        }
    }

    /// Match parts on `text_row` (`0` = oldest scrollback row); empty while the bar is closed.
    pub(super) fn find_hits_on_row(&self, text_row: usize) -> Vec<RowHit> {
        self.find
            .as_ref()
            .map_or_else(Vec::new, |find| find.matches.hits_on_row(text_row))
    }

    pub(super) fn render_find_bar(&self, cx: &Context<'_, Self>) -> Option<creso_kit::AnyElement> {
        let find = self.find.as_ref()?;
        let theme = cx.theme();
        Some(
            div()
                .id("terminal-find")
                .key_context(FIND_BAR_CONTEXT)
                .absolute()
                .top_1()
                .right_3()
                .w(rems(26.))
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .shadow_md()
                .occlude()
                .on_click(|_, _, cx| cx.stop_propagation())
                // Capture the field's MoveUp/MoveDown (no-ops in a single-line input) to walk
                // its history, like Project Search.
                .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                    if this.navigate_find_history(true, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                    if this.navigate_find_history(false, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .on_action(cx.listener(|this, _: &CloseFileFind, window, cx| {
                    this.close_find(window, cx);
                }))
                // Escape in the field arrives as the global Escape action; take it before the
                // workspace does.
                .on_action(cx.listener(|this, _: &DismissModal, window, cx| {
                    this.close_find(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleSearchMatchCase, _, cx| {
                    this.toggle_find_match_case(cx);
                }))
                .on_action(cx.listener(Self::on_find_in_terminal))
                // One field only: Tab stays in it.
                .on_action(|_: &CycleFindField, _, _| {})
                .child(render_find_row(
                    FindRow {
                        id: 0,
                        query: find.query.clone(),
                        match_case: find.match_case,
                        label: find.matches.label(find.query_text.is_empty()).into(),
                        has_matches: find.matches.has_matches(),
                        leading: None,
                        error: None,
                        pattern_toggles: None,
                        on_toggle_case: Box::new(cx.listener(|this, _, _, cx| {
                            this.toggle_find_match_case(cx);
                        })),
                        on_previous: Box::new(cx.listener(|this, _, _, cx| {
                            this.step_find(false, cx);
                        })),
                        on_next: Box::new(cx.listener(|this, _, _, cx| this.step_find(true, cx))),
                        on_close: Box::new(
                            cx.listener(|this, _, window, cx| this.close_find(window, cx)),
                        ),
                    },
                    theme.danger,
                ))
                .into_any_element(),
        )
    }
}

/// Captures the tab's text (or reuses `cached` when the tab has not changed) and matches it.
fn search_session(
    tab_id: u64,
    session: &TerminalSession,
    cached: Option<Arc<TerminalText>>,
    query: &str,
    match_case: bool,
) -> SearchResult {
    let text = cached
        .filter(|text| text.revision == session.revision())
        .unwrap_or_else(|| Arc::new(session.text()));
    let matches = find_matches(&text.rows, query, match_case);
    SearchResult {
        tab_id,
        text,
        matches,
    }
}

/// What the perf harness checks of the find bar and the grid.
#[cfg(feature = "test-support")]
impl TerminalView {
    /// The find bar's status label, or `None` while it is closed.
    pub fn find_label(&self) -> Option<String> {
        let find = self.find.as_ref()?;
        Some(find.matches.label(find.query_text.is_empty()))
    }

    /// Whether the find bar's field has the keyboard focus.
    pub fn find_has_focus(&self, window: &Window, cx: &creso_kit::App) -> bool {
        use creso_kit::Focusable as _;
        self.find
            .as_ref()
            .is_some_and(|find| find.query.focus_handle(cx).is_focused(window))
    }

    /// Plain text of the active tab's visible rows.
    pub fn visible_text(&self) -> String {
        self.active_frame().map_or_else(String::new, |frame| {
            frame
                .snapshot
                .rows
                .iter()
                .map(creso_terminal::TerminalRow::plain_text)
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// Lines the active tab is scrolled up into its history.
    pub fn scroll_offset(&self) -> usize {
        self.active_frame()
            .map_or(0, |frame| frame.snapshot.scrollback_offset)
    }
}
