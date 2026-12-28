//! The Rename Symbol overlays: the name input, and the preview of the files and changed lines
//! with Apply and Cancel.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::collections::HashSet;

use creso_kit::component::ActiveTheme;
use creso_kit::component::Sizable as _;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::input::{Input, InputEvent, InputState};
use creso_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::rename_plan::{MAX_PREVIEW_LINES, PlannedFile, RenamePlan};

const INPUT_WIDTH_PX: f32 = 420.0;
const PREVIEW_WIDTH_PX: f32 = 720.0;
const LIST_MAX_HEIGHT_PX: f32 = 420.0;

/// What the name input asks the workspace to do.
pub(super) enum RenameInputEvent {
    Submit(String),
    Cancel,
}

/// The new name, prefilled with the current one.
pub(crate) struct RenameInput {
    input: Entity<InputState>,
    _subscription: Subscription,
}

impl EventEmitter<RenameInputEvent> for RenameInput {}

impl RenameInput {
    pub(super) fn new(name: &str, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("language_tools.rename_view.new_name"),
                window,
                cx,
            )
        });
        input.update(cx, |state, cx| {
            state.set_value(name, window, cx);
            let len = state.value().len();
            if len > 0 {
                state.set_selected_range(0..len, cx);
            }
        });
        let subscription = cx.subscribe(&input, |_: &mut Self, input, event, cx| {
            if let InputEvent::PressEnter { .. } = event {
                cx.emit(RenameInputEvent::Submit(input.read(cx).value().to_string()));
            }
        });
        Self {
            input,
            _subscription: subscription,
        }
    }

    /// The input's focus.
    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for RenameInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("RenameInput");
        let theme = cx.theme();
        div()
            .id("rename-symbol-card")
            .flex()
            .flex_col()
            .w(px(INPUT_WIDTH_PX))
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .shadow_xl()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_sm()
                    .child(tr!("language_tools.shared.rename_symbol")),
            )
            .child(Input::new(&self.input))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr!("language_tools.rename_view.enter_to_preview_esc")),
                    )
                    .child(
                        Button::new("rename-symbol-cancel")
                            .small()
                            .ghost()
                            .label(tr!("common.cancel"))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(RenameInputEvent::Cancel);
                            })),
                    ),
            )
    }
}

/// What the preview asks the workspace to do.
pub(super) enum RenamePreviewEvent {
    Apply,
    Cancel,
}

/// The files of a rename with their number of changes; a file expands to its changed lines.
pub(crate) struct RenamePreview {
    plan: RenamePlan,
    expanded: HashSet<usize>,
    selected: usize,
    scroll: ScrollHandle,
    pub(super) focus_handle: FocusHandle,
}

impl EventEmitter<RenamePreviewEvent> for RenamePreview {}

impl RenamePreview {
    pub(super) fn new(plan: RenamePlan, cx: &Context<'_, Self>) -> Self {
        // A rename in one file shows its lines right away.
        let expanded = if plan.files.len() == 1 {
            HashSet::from([0])
        } else {
            HashSet::new()
        };
        Self {
            plan,
            expanded,
            selected: 0,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub(super) const fn plan(&self) -> &RenamePlan {
        &self.plan
    }

    pub(super) fn move_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let Some(last) = self.plan.files.len().checked_sub(1) else {
            return;
        };
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        cx.notify();
    }

    fn toggle(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        if !self.expanded.remove(&index) {
            self.expanded.insert(index);
        }
        self.selected = index;
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        match event.keystroke.key.as_str() {
            "enter" => cx.emit(RenamePreviewEvent::Apply),
            "space" => self.toggle(self.selected, cx),
            "right" => {
                self.expanded.insert(self.selected);
                cx.notify();
            }
            "left" => {
                self.expanded.remove(&self.selected);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_file(
        &self,
        index: usize,
        file: &PlannedFile,
        cx: &Context<'_, Self>,
    ) -> creso_kit::Div {
        let theme = cx.theme();
        let expanded = self.expanded.contains(&index);
        let count = file.edits.len();
        let changes = tr_n!("language_tools.rename_view.changes", count);
        let header = div()
            .id(("rename-file", index))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .when(index == self.selected, |row| row.bg(theme.sidebar_accent))
            .hover(|style| style.bg(theme.sidebar_accent))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(index, cx)))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(12.0))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if expanded { "▾" } else { "▸" }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_sm()
                    .truncate()
                    .child(file.label.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(changes),
            );
        let mut block = div().flex().flex_col().child(header);
        if expanded {
            for line in &file.lines {
                block = block.child(
                    div()
                        .flex()
                        .flex_col()
                        .pl_8()
                        .pr_3()
                        .py_0p5()
                        .text_xs()
                        .child(
                            div()
                                .truncate()
                                .text_color(theme.danger)
                                .child(format!("{:>5}  − {}", line.line, line.before)),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_color(theme.success)
                                .child(format!("{:>5}  + {}", "", line.after)),
                        ),
                );
            }
            if file.lines.len() >= MAX_PREVIEW_LINES {
                block = block.child(
                    div()
                        .pl_8()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr!(
                            "language_tools.rename_view.first_changed_lines_shown",
                            max_preview_lines = MAX_PREVIEW_LINES
                        )),
                );
            }
        }
        block
    }
}

impl Render for RenamePreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("RenamePreview");
        let theme = cx.theme();
        let files = self.plan.files.len();
        let title = tr!(
            "language_tools.rename_view.title",
            changes = self.plan.edit_count(),
            files = tr_n!("language_tools.shared.files", files)
        );
        let mut list = div()
            .id("rename-preview-list")
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .max_h(px(LIST_MAX_HEIGHT_PX))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for (index, file) in self.plan.files.iter().enumerate() {
            list = list.child(self.render_file(index, file, cx));
        }
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!(
                        "language_tools.rename_view.open_files_change_in_the_editor"
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        Button::new("rename-preview-cancel")
                            .small()
                            .ghost()
                            .label(tr!("common.cancel"))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(RenamePreviewEvent::Cancel);
                            })),
                    )
                    .child(
                        Button::new("rename-preview-apply")
                            .small()
                            .primary()
                            .label(tr!("language_tools.rename_view.apply"))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(RenamePreviewEvent::Apply);
                            })),
                    ),
            );
        div()
            .id("rename-preview-card")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .w(px(PREVIEW_WIDTH_PX))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_xl()
            .shadow_xl()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px_4()
                    .py_2p5()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_sm()
                    .child(title),
            )
            .child(list)
            .child(footer)
    }
}
