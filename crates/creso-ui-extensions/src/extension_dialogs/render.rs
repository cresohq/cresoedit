//! Rendering of extension pick lists and forms, in the Quick Open look.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::view::{Body, Control, DialogView, FormBody, PickBody};
use creso_ui_shared::actions::{ModalSelectNext, ModalSelectPrev};

const CARD_WIDTH_PX: f32 = 560.0;
const LIST_MAX_HEIGHT_PX: f32 = 360.0;
/// Rows drawn at most; the filter narrows longer lists.
pub(super) const MAX_ROWS: usize = 200;

impl Render for DialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        creso_ui_shared::render_span!("ExtensionDialog");
        let theme = cx.theme();
        let (title, hint, body) = match &self.body {
            Body::Pick(body) => (
                body.pick.title.clone(),
                if body.pick.multiple {
                    tr!("extensions.extension_dialogs.tab_to_check_enter_esc")
                } else {
                    tr!("extensions.extension_dialogs.enter_esc")
                },
                Self::render_pick(body, cx),
            ),
            Body::Form(body) => (
                body.input.title.clone(),
                tr!("extensions.extension_dialogs.enter_to_submit_esc"),
                Self::render_form(body, cx),
            ),
        };
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(theme.border)
            .child(div().text_sm().min_w_0().truncate().child(title))
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            );
        div()
            .id("extension-dialog-card")
            .track_focus(&self.focus_handle)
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
            .on_action(cx.listener(|this, _: &ModalSelectNext, _, cx| {
                this.move_selection(1, cx);
            }))
            .on_action(cx.listener(|this, _: &ModalSelectPrev, _, cx| {
                this.move_selection(-1, cx);
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter"
                    && !event.keystroke.modifiers.modified()
                    && this.enter_submits_form(window, cx)
                {
                    this.confirm(cx);
                    cx.stop_propagation();
                    return;
                }
                let multiple = matches!(&this.body, Body::Pick(body) if body.pick.multiple);
                if multiple && event.keystroke.key == "tab" && !event.keystroke.modifiers.modified()
                {
                    if let Body::Pick(body) = &this.body {
                        let row = body.selected;
                        this.toggle(row, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(header)
            .child(body)
    }
}

impl DialogView {
    fn render_pick(body: &PickBody, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut list = div()
            .id("extension-dialog-list")
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .max_h(px(LIST_MAX_HEIGHT_PX))
            .overflow_y_scroll()
            .track_scroll(&body.scroll);
        for (row, &index) in body.visible.iter().take(MAX_ROWS).enumerate() {
            if let Some(row) = Self::render_pick_row(body, row, index, cx) {
                list = list.child(row);
            }
        }
        let hidden = body.visible.len().saturating_sub(MAX_ROWS);
        let message = if body.visible.is_empty() {
            Some(tr!("extensions.extension_dialogs.nothing_matches_the_filter").to_owned())
        } else if hidden > 0 {
            Some(tr!(
                "extensions.extension_dialogs.more_type_to_narrow_the_list",
                hidden
            ))
        } else {
            None
        };
        if let Some(message) = message {
            list = list.child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(message),
            );
        }
        let mut column = div()
            .flex()
            .flex_col()
            .child(div().px_3().pt_3().child(Input::new(&body.filter)))
            .child(list);
        if body.pick.multiple {
            column = column.child(
                div()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!(
                        "extensions.extension_dialogs.checked",
                        count = body.checked.len()
                    )),
            );
        }
        column
    }

    fn render_pick_row(
        body: &PickBody,
        row: usize,
        index: usize,
        cx: &Context<'_, Self>,
    ) -> Option<impl IntoElement + use<>> {
        let item = body.pick.items.get(index)?;
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let mut line = div().flex().flex_row().items_center().gap_2().min_w_0();
        if body.pick.multiple {
            line = line.child(
                div()
                    .flex_shrink_0()
                    .w(px(14.0))
                    .text_color(theme.primary)
                    .child(if body.checked.contains(&index) {
                        "✓"
                    } else {
                        ""
                    }),
            );
        }
        line = line.child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(item.label.clone()),
        );
        if let Some(detail) = &item.detail {
            line = line.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(detail.clone()),
            );
        }
        Some(
            div()
                .id(("extension-dialog-row", index))
                .px_3()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .bg(if row == body.selected {
                    selected_surface
                } else {
                    theme.popover
                })
                .hover(move |style| style.bg(selected_surface))
                .on_click(cx.listener(move |this, _, _, cx| this.click_row(row, cx)))
                .child(line),
        )
    }

    fn render_form(body: &FormBody, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut column = div().flex().flex_col().gap_3().p_4();
        for (index, (field, control)) in body.input.fields.iter().zip(&body.controls).enumerate() {
            let label = div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(field.label.clone());
            let widget: AnyElement = match control {
                Control::Line(state) => Input::new(state).into_any_element(),
                Control::Area(state) => Textarea::new(state).into_any_element(),
                Control::Checked(checked) => Checkbox::new(("extension-dialog-check", index))
                    .label(field.label.clone())
                    .checked(*checked)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        this.set_checked(index, *checked, cx);
                    }))
                    .into_any_element(),
                Control::Choice(choice) => Self::render_choice(field, index, *choice, cx),
            };
            let mut row = div().flex().flex_col().gap_1();
            if !matches!(control, Control::Checked(_)) {
                row = row.child(label);
            }
            row = row.child(widget);
            if let Some(Some(error)) = body.errors.get(index) {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error.clone()),
                );
            }
            column = column.child(row);
        }
        column.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("extension-dialog-cancel")
                        .small()
                        .ghost()
                        .label(tr!("common.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                )
                .child(
                    Button::new("extension-dialog-submit")
                        .small()
                        .primary()
                        .label(tr!("extensions.extension_dialogs.submit"))
                        .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                ),
        )
    }

    fn render_choice(
        field: &creso_extension_api::dialog::Field,
        index: usize,
        choice: Option<usize>,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let creso_extension_api::dialog::FieldKind::Choice { options } = &field.kind else {
            return div().into_any_element();
        };
        let mut row = div().flex().flex_row().flex_wrap().gap_1();
        for (option, label) in options.iter().enumerate() {
            let id = ("extension-dialog-choice", index * 1000 + option);
            let button = Button::new(id)
                .xsmall()
                .label(label.clone())
                .on_click(cx.listener(move |this, _, _, cx| this.choose(index, option, cx)));
            row = row.child(if choice == Some(option) {
                button.primary()
            } else {
                button.ghost()
            });
        }
        row.into_any_element()
    }
}
