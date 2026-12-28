//! The Problems list modal: one row per problem, ↑↓ to move, Enter or a click to open it.

use creso_extension_api::language::Severity;
use creso_kit::component::ActiveTheme;
use creso_kit::{
    Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative,
};

use super::editor_tools::severity_color;
use super::problems::{ProblemRow, summary};

const CARD_WIDTH_PX: f32 = 640.0;
const LIST_MAX_HEIGHT_PX: f32 = 420.0;

/// What the list asks the workspace to do.
pub(super) enum ProblemsEvent {
    /// Open the file at this problem.
    Open(ProblemRow),
}

pub(crate) struct ProblemsView {
    rows: Vec<ProblemRow>,
    /// Whether any extension provides language tools.
    active: bool,
    selected: usize,
    scroll: ScrollHandle,
    pub(super) focus_handle: FocusHandle,
}

impl EventEmitter<ProblemsEvent> for ProblemsView {}

impl ProblemsView {
    pub(super) fn new(rows: Vec<ProblemRow>, active: bool, cx: &Context<'_, Self>) -> Self {
        Self {
            rows,
            active,
            selected: 0,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Replaces the rows, keeping the selected problem selected when it is still there.
    pub(super) fn set_rows(&mut self, rows: Vec<ProblemRow>, cx: &mut Context<'_, Self>) {
        if rows == self.rows {
            return;
        }
        let current = self.rows.get(self.selected);
        self.selected = current
            .and_then(|current| rows.iter().position(|row| row == current))
            .unwrap_or_else(|| self.selected.min(rows.len().saturating_sub(1)));
        self.rows = rows;
        cx.notify();
    }

    pub(super) fn move_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        if event.keystroke.key == "enter"
            && let Some(row) = self.rows.get(self.selected)
        {
            cx.emit(ProblemsEvent::Open(row.clone()));
            cx.stop_propagation();
        }
    }

    fn render_row(
        &self,
        index: usize,
        row: &ProblemRow,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected = index == self.selected;
        let color = severity_color(row.severity, cx);
        let label = match row.severity {
            Severity::Error => tr!("language_tools.shared.error"),
            Severity::Warning => tr!("language_tools.shared.warning"),
            Severity::Info => tr!("language_tools.shared.info"),
            Severity::Hint => tr!("language_tools.shared.hint"),
        };
        let location = format!("{}:{}:{}", row.file, row.line, row.column);
        let source = row.code.as_ref().map_or_else(
            || row.source.to_string(),
            |code| format!("{} ({code})", row.source),
        );
        let target = row.clone();
        div()
            .id(("problem-row", index))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .when(selected, |row| row.bg(theme.sidebar_accent))
            .hover(|style| style.bg(theme.sidebar_accent))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ProblemsEvent::Open(target.clone()));
            }))
            .child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .rounded_sm()
                    .bg(color.opacity(0.15))
                    .text_xs()
                    .text_color(color)
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_sm().truncate().child(row.message.clone()))
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(source),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(relative(0.35))
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(location),
            )
    }
}

impl Render for ProblemsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("ProblemsView");
        let theme = cx.theme();
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(theme.border)
            .child(div().text_sm().child(tr!(
                "language_tools.problems_view.problems",
                rows = summary(&self.rows)
            )))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("language_tools.shared.enter_to_open_esc")),
            );
        let mut list = div()
            .id("problems-list")
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .max_h(px(LIST_MAX_HEIGHT_PX))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for (index, row) in self.rows.iter().enumerate() {
            list = list.child(self.render_row(index, row, cx));
        }
        if self.rows.is_empty() {
            let note = if self.active {
                tr!("language_tools.problems_view.no_problems_in_open_files")
            } else {
                tr!("language_tools.problems_view.install_an_extension_with_language")
            };
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note),
            );
        }
        div()
            .id("problems-card")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .w(px(CARD_WIDTH_PX))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_xl()
            .shadow_xl()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(list)
    }
}
