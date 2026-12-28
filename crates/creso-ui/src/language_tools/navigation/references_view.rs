//! The Find References list: a header per file, one row per reference with its line and the
//! match marked. ↑↓ move, Enter or a click opens the reference. Only the visible rows are built.

use creso_kit::component::ActiveTheme;
use creso_kit::{
    AnyElement, Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, ScrollStrategy, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};

use super::references::{Entry, ReferenceGroup, ReferenceRow, entries, step, summary};

const CARD_WIDTH_PX: f32 = 720.0;
const ROW_HEIGHT_PX: f32 = 26.0;
const LIST_MAX_HEIGHT_PX: f32 = 440.0;
/// Vertical padding of the list (`p_1`, both sides), which the rows must fit inside.
const LIST_PADDING_PX: f32 = 8.0;

/// What the list asks the workspace to do.
pub(super) enum ReferencesEvent {
    /// Open the file at this reference.
    Open(ReferenceRow),
}

pub(crate) struct ReferencesView {
    groups: Vec<ReferenceGroup>,
    entries: Vec<Entry>,
    /// Index into `entries` of the selected reference.
    selected: usize,
    scroll: UniformListScrollHandle,
    pub(super) focus_handle: FocusHandle,
}

impl EventEmitter<ReferencesEvent> for ReferencesView {}

impl ReferencesView {
    pub(super) fn new(groups: Vec<ReferenceGroup>, cx: &Context<'_, Self>) -> Self {
        let entries = entries(&groups);
        let selected = step(&entries, 0, 0).unwrap_or(0);
        Self {
            groups,
            entries,
            selected,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub(super) fn move_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        if let Some(next) = step(&self.entries, self.selected, delta)
            && next != self.selected
        {
            self.selected = next;
            self.scroll.scroll_to_item(next, ScrollStrategy::Center);
            cx.notify();
        }
    }

    fn row(&self, index: usize) -> Option<&ReferenceRow> {
        match self.entries.get(index)? {
            Entry::Reference(group, row) => self.groups.get(*group)?.rows.get(*row),
            Entry::File(_) => None,
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        if event.keystroke.key == "enter"
            && let Some(row) = self.row(self.selected)
        {
            cx.emit(ReferencesEvent::Open(row.clone()));
            cx.stop_propagation();
        }
    }

    fn render_entry(&self, index: usize, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let base = div()
            .id(("reference-entry", index))
            .h(px(ROW_HEIGHT_PX))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .overflow_hidden()
            .whitespace_nowrap();
        match *self.entries.get(index)? {
            Entry::File(group) => {
                let group = self.groups.get(group)?;
                let count = group.rows.len();
                Some(
                    base.child(div().text_sm().truncate().child(group.label.clone()))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(group.note.map_or_else(
                                    || count.to_string(),
                                    |note| format!("{count} · {note}"),
                                )),
                        )
                        .when(group.outside, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(theme.warning)
                                    .child(tr!(
                                        "language_tools.references_view.outside_the_project"
                                    )),
                            )
                        })
                        .into_any_element(),
                )
            }
            Entry::Reference(..) => {
                let row = self.row(index)?;
                let target = row.clone();
                let selected = index == self.selected;
                let location = if row.preview.is_some() {
                    format!("{}:{}", row.line, row.column)
                } else {
                    tr!("language_tools.references_view.byte", offset = row.offset)
                };
                let mut line = div()
                    .flex()
                    .flex_row()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .text_sm();
                if let Some(preview) = &row.preview {
                    let text = preview.text.as_str();
                    let mark = preview.highlight.clone();
                    let before = text.get(..mark.start).unwrap_or_default().to_owned();
                    let matched = text.get(mark.clone()).unwrap_or_default().to_owned();
                    let after = text.get(mark.end..).unwrap_or_default().to_owned();
                    line = line
                        .child(div().flex_shrink_0().child(before))
                        .child(
                            div()
                                .flex_shrink_0()
                                .rounded_sm()
                                .bg(theme.primary.opacity(0.22))
                                .child(matched),
                        )
                        .child(div().min_w_0().truncate().child(after));
                }
                Some(
                    base.pl_6()
                        .rounded_md()
                        .cursor_pointer()
                        .when(selected, |row| row.bg(theme.sidebar_accent))
                        .hover(|style| style.bg(theme.sidebar_accent))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ReferencesEvent::Open(target.clone()));
                        }))
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(px(64.0))
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(location),
                        )
                        .child(line)
                        .into_any_element(),
                )
            }
        }
    }
}

impl Render for ReferencesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("ReferencesView");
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
                "language_tools.references_view.references",
                groups = summary(&self.groups)
            )))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("language_tools.shared.enter_to_open_esc")),
            );
        #[expect(
            clippy::cast_precision_loss,
            reason = "row counts are far below f32 precision limits"
        )]
        let height = (self.entries.len() as f32)
            .mul_add(ROW_HEIGHT_PX, LIST_PADDING_PX)
            .min(LIST_MAX_HEIGHT_PX);
        let list = div().h(px(height)).w_full().p_1().child(
            uniform_list(
                "references-list",
                self.entries.len(),
                cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|index| view.render_entry(index, cx))
                        .collect()
                }),
            )
            .size_full()
            .track_scroll(&self.scroll),
        );
        div()
            .id("references-card")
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
