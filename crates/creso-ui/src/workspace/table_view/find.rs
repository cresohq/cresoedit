//! ⌘F search for a cell and the row filter. Both read every row, so they run on the
//! background executor; results for an older text are dropped.

use std::sync::Arc;
use std::time::Duration;

use creso_core::table::{filter_rows, find_cell};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Styled as _, Subscription, Task, Window,
    div, px,
};

use super::TableView;
use super::selection::{Cell, ShownRows};

/// Pause after typing in the filter before the rows are filtered.
const FILTER_DELAY: Duration = Duration::from_millis(150);

/// An open input bar (find or filter).
pub(super) struct Bar {
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// Search and filter state of a tab.
#[derive(Default)]
pub(super) struct FindState {
    find: Option<Bar>,
    filter: Option<Bar>,
    match_case: bool,
    /// The filter text the shown rows follow (empty: every row).
    filter_query: String,
    filter_task: Option<Task<()>>,
    find_task: Option<Task<()>>,
    /// The matching cell as (record, column), so it survives filtering.
    found: Option<(usize, usize)>,
    message: Option<SharedString>,
}

impl FindState {
    pub(super) fn filter_query(&self) -> &str {
        &self.filter_query
    }

    /// A filter run for a newer text is still on its way.
    pub(super) const fn filter_pending(&self) -> bool {
        self.filter_task.is_some()
    }

    /// Forgets the find match (its record index no longer names the same row).
    pub(super) const fn forget_match(&mut self) {
        self.found = None;
    }
}

impl TableView {
    /// The matching cell where it is shown.
    pub(super) fn found_cell(&self) -> Option<Cell> {
        let (record, column) = self.find.found?;
        Some((self.rows.index_of(record)?, column))
    }

    /// Whether the keyboard focus is in this tab: on the grid, in a cell, or in the find or
    /// filter field. The fields sit above the grid, outside its focus handle.
    pub(crate) fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            || self.cell_editor_focused(window, cx)
            || [&self.find.find, &self.find.filter]
                .into_iter()
                .flatten()
                .any(|bar| bar.input.read(cx).focus_handle(cx).is_focused(window))
    }

    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.editing.is_some() {
            return;
        }
        let bar = self.find.find.take().unwrap_or_else(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in cells"));
            let subscription = cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => this.search(true, true, cx),
                    InputEvent::PressEnter { shift, .. } => this.search(!shift, false, cx),
                    _ => {}
                },
            );
            Bar {
                input,
                _subscription: subscription,
            }
        });
        bar.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.find.find = Some(bar);
        cx.notify();
    }

    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let bar = self.find.filter.take().unwrap_or_else(|| {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder("Show rows that contain…"));
            let subscription =
                cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.find.filter_query = input.read(cx).value().to_string();
                        this.schedule_filter(FILTER_DELAY, cx);
                    }
                });
            Bar {
                input,
                _subscription: subscription,
            }
        });
        bar.input.update(cx, |input, cx| input.focus(window, cx));
        self.find.filter = Some(bar);
        cx.notify();
    }

    fn close_bars(&mut self, find: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if find {
            self.find.find = None;
            self.find.find_task = None;
            self.find.found = None;
            self.find.message = None;
        } else {
            self.find.filter = None;
            if !self.find.filter_query.is_empty() {
                self.find.filter_query.clear();
                self.schedule_filter(Duration::ZERO, cx);
            }
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Filters the rows again after the table changed.
    pub(super) fn refresh_filter(&mut self, cx: &mut Context<'_, Self>) {
        self.schedule_filter(Duration::ZERO, cx);
    }

    fn schedule_filter(&mut self, delay: Duration, cx: &mut Context<'_, Self>) {
        let query = self.find.filter_query.clone();
        let first = self.first_row();
        if query.is_empty() {
            self.find.filter_task = None;
            self.rows = ShownRows::All {
                first,
                count: self.table.row_count() - first,
            };
            self.after_rows_changed(cx);
            return;
        }
        let table = Arc::clone(&self.table);
        let rope = self.table_rope.clone();
        let generation = self.generation;
        self.find.filter_task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let rows = cx
                .background_executor()
                .spawn(async move { filter_rows(&table, &rope, &query, first) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.generation == generation {
                    view.find.filter_task = None;
                    view.rows = ShownRows::Filtered(Arc::from(rows));
                    view.after_rows_changed(cx);
                }
            });
        }));
    }

    fn after_rows_changed(&mut self, cx: &mut Context<'_, Self>) {
        self.selection
            .clamp(self.rows.len().max(1), self.column_count());
        self.top = self.top.min(self.rows.len().saturating_sub(1));
        cx.notify();
    }

    /// Finds the next (or previous) cell containing the query. `incremental` (typing) may
    /// match the active cell itself.
    fn search(&mut self, forward: bool, incremental: bool, cx: &mut Context<'_, Self>) {
        let Some(bar) = self.find.find.as_ref() else {
            return;
        };
        let query = bar.input.read(cx).value().to_string();
        self.find.found = None;
        self.find.message = None;
        if query.is_empty() {
            self.find.find_task = None;
            cx.notify();
            return;
        }
        let rows: Vec<usize> = self.rows.records(0..self.rows.len());
        let columns = self.table.column_count().max(1);
        let total = rows.len() * columns;
        let (index, column) = self.selection.active;
        let mut from = (
            index.min(rows.len().saturating_sub(1)),
            column.min(columns - 1),
        );
        if incremental && total > 0 {
            // Start one cell back, so the active cell itself can match.
            let position = (from.0 * columns + from.1 + total - 1) % total;
            from = (position / columns, position % columns);
        }
        let table = Arc::clone(&self.table);
        let rope = self.table_rope.clone();
        let match_case = self.find.match_case;
        let generation = self.generation;
        self.find.find_task = Some(cx.spawn(async move |this, cx| {
            let (found, rows) = cx
                .background_executor()
                .spawn(async move {
                    let found = find_cell(&table, &rope, &query, match_case, &rows, from, forward);
                    (found, rows)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                match found {
                    Some((index, column)) => {
                        view.find.found = rows.get(index).map(|&record| (record, column));
                        view.selection.move_to((index, column), false);
                        view.reveal_active();
                    }
                    None => view.find.message = Some("No results".into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn render_find_bar(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let bar = self.find.find.as_ref()?;
        let id = self.doc_id.raw();
        let has_query = !bar.input.read(cx).value().is_empty();
        let label = if self.find.find_task.is_some() && self.find.found.is_none() {
            SharedString::default()
        } else {
            self.find.message.clone().unwrap_or_default()
        };
        Some(
            div()
                .id(("table-find-bar", id))
                .key_context("FileFind")
                .flex_shrink_0()
                .p_1()
                .bg(cx.theme().secondary)
                .on_action(
                    cx.listener(|this, _: &crate::actions::CloseFileFind, window, cx| {
                        this.close_bars(true, window, cx);
                    }),
                )
                // Escape in the field arrives as the global `DismissModal`; take it before the
                // workspace does.
                .on_action(
                    cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                        this.close_bars(true, window, cx);
                    }),
                )
                .child(crate::file_find::render_find_row(
                    crate::file_find::FindRow {
                        id,
                        query: bar.input.clone(),
                        match_case: self.find.match_case,
                        label,
                        has_matches: has_query,
                        leading: None,
                        error: None,
                        pattern_toggles: None,
                        on_toggle_case: Box::new(cx.listener(|this, _, _, cx| {
                            this.find.match_case = !this.find.match_case;
                            this.search(true, true, cx);
                        })),
                        on_previous: Box::new(
                            cx.listener(|this, _, _, cx| this.search(false, false, cx)),
                        ),
                        on_next: Box::new(
                            cx.listener(|this, _, _, cx| this.search(true, false, cx)),
                        ),
                        on_close: Box::new(
                            cx.listener(|this, _, window, cx| this.close_bars(true, window, cx)),
                        ),
                    },
                    cx.theme().danger,
                ))
                .into_any_element(),
        )
    }

    pub(super) fn render_filter_bar(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let bar = self.find.filter.as_ref()?;
        let theme = cx.theme();
        let id = self.doc_id.raw();
        let label = if self.find.filter_query.is_empty() {
            String::new()
        } else if self.find.filter_task.is_some() && !self.rows.is_filtered() {
            "Filtering…".to_owned()
        } else {
            format!("{} rows shown", self.rows.len())
        };
        Some(
            div()
                .id(("table-filter-bar", id))
                .key_context("FileFind")
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .p_1()
                .bg(theme.secondary)
                .on_action(
                    cx.listener(|this, _: &crate::actions::CloseFileFind, window, cx| {
                        this.close_bars(false, window, cx);
                    }),
                )
                .on_action(
                    cx.listener(|this, _: &crate::actions::DismissModal, window, cx| {
                        this.close_bars(false, window, cx);
                    }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Filter"),
                )
                .child(div().w(px(320.0)).child(Input::new(&bar.input).small()))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(div().flex_1())
                .child(
                    Button::new(("table-filter-close", id))
                        .xsmall()
                        .ghost()
                        .label("Clear Filter")
                        .tooltip("Show every row again (hidden rows are never removed)")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_bars(false, window, cx)),
                        ),
                )
                .into_any_element(),
        )
    }
}
