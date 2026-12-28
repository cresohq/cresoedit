use crate::theme::pack_directory;
use crate::workspace::CresoWorkspace;
use creso_kit::component::{
    ActiveTheme, Sizable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
    switch::Switch,
};
use creso_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px, rems,
};

/// Width the text of a settings row keeps next to the control.
pub(super) const ROW_TEXT_MIN_REMS: f32 = 10.0;

impl CresoWorkspace {
    pub(super) fn choice_menu(
        id: &'static str,
        choices: Vec<(String, String)>,
        selected: &str,
        cx: &Context<'_, Self>,
        choose: fn(&mut Self, String, &mut Window, &mut Context<'_, Self>),
    ) -> impl IntoElement {
        let selected = selected.to_owned();
        let label = choices
            .iter()
            .find(|(id, _)| *id == selected)
            .map_or(&selected, |(_, label)| label)
            .clone();
        let workspace = cx.weak_entity();
        Button::new(id)
            .small()
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                for (key, label) in &choices {
                    let key = key.clone();
                    let workspace = workspace.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(key == selected)
                            .on_click(move |_, window, cx| {
                                let _ = workspace
                                    .update(cx, |ws, cx| choose(ws, key.clone(), window, cx));
                            }),
                    );
                }
                menu
            })
    }

    /// A row with an on/off switch that calls `toggle` when it is clicked.
    pub(super) fn render_toggle_row(
        &self,
        label: &'static str,
        description: impl Into<String>,
        id: &'static str,
        enabled: bool,
        cx: &Context<'_, Self>,
        toggle: impl Fn(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) -> Div {
        let switch = Switch::new(id)
            .small()
            .checked(enabled)
            .accessibility_label(String::from(label))
            .on_change(cx.listener(move |ws, _, window, cx| toggle(ws, window, cx)));
        self.render_setting_row(label, description, switch, cx)
    }

    /// A row with `switch`, which calls `set` with its new state.
    pub(super) fn render_switch_row(
        &self,
        label: &'static str,
        description: impl Into<String>,
        switch: Switch,
        cx: &Context<'_, Self>,
        set: impl Fn(&mut Self, bool, &mut Context<'_, Self>) + 'static,
    ) -> Div {
        let switch = switch
            .small()
            .accessibility_label(String::from(label))
            .on_change(cx.listener(move |ws, enabled, _, cx| set(ws, *enabled, cx)));
        self.render_setting_row(label, description, switch, cx)
    }

    pub(super) fn directory_button(
        folder: &'static str,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        Button::new(folder)
            .small()
            .label(label)
            .on_click(cx.listener(move |_, _, _, cx| {
                let path = pack_directory(folder);
                cx.spawn(async move |_, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(
                            #[expect(
                                clippy::disallowed_methods,
                                reason = "runs on the background executor"
                            )]
                            async move {
                                std::fs::create_dir_all(&path).map(|()| path)
                            },
                        )
                        .await;
                    match result {
                        Ok(path) => {
                            cx.update(|cx| cx.open_with_system(&path));
                        }
                        Err(err) => tracing::warn!(?err, "Unable to open settings folder"),
                    }
                })
                .detach();
            }))
    }

    pub(super) fn render_setting_row(
        &self,
        title: impl Into<String>,
        description: impl Into<String>,
        control: impl IntoElement,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let _ = self;
        let text = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.foreground)
                    .child(title.into()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(description.into()),
            );
        setting_row_layout(text, control)
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
    }

    pub(super) fn render_pill_choice<F>(
        id: &'static str,
        label: &'static str,
        active: bool,
        cx: &Context<'_, Self>,
        on_click: F,
    ) -> impl IntoElement
    where
        F: Fn(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    {
        let theme = cx.theme();
        let active_surface = theme.primary;
        let active_text = theme.primary_foreground;
        let idle_surface = theme.secondary;
        let idle_text = theme.secondary_foreground;
        let hover_surface = theme.secondary_hover;

        div()
            .id(id)
            .debug_selector(|| format!("pill-{id}"))
            .px_2p5()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .bg(if active { active_surface } else { idle_surface })
            .text_color(if active { active_text } else { idle_text })
            .hover(move |s| {
                s.bg(if active {
                    active_surface
                } else {
                    hover_surface
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                on_click(this, window, cx);
            }))
            .child(label)
    }

    /// One button per choice `(value, id, label)`; the one for `current` is highlighted.
    pub(super) fn render_choices<T: Copy + PartialEq + 'static>(
        current: T,
        choices: impl IntoIterator<Item = (T, &'static str, &'static str)>,
        cx: &Context<'_, Self>,
        set: impl Fn(&mut Self, T, &mut Context<'_, Self>) + Copy + 'static,
    ) -> Div {
        choices
            .into_iter()
            .fold(button_group(), |row, (choice, id, label)| {
                row.child(Self::render_pill_choice(
                    id,
                    label,
                    current == choice,
                    cx,
                    move |ws, _, cx| set(ws, choice, cx),
                ))
            })
    }

    /// `−` value `+`, with the value centered in `width_rems`; `step` receives whether to go up.
    pub(super) fn render_stepper(
        ids: (&'static str, &'static str),
        width_rems: f32,
        value: impl IntoElement,
        cx: &Context<'_, Self>,
        step: impl Fn(&mut Self, bool, &mut Window, &mut Context<'_, Self>) + Copy + 'static,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(Self::render_step_button(
                ids.0,
                "−",
                cx,
                move |ws, window, cx| step(ws, false, window, cx),
            ))
            .child(
                div()
                    .w(rems(width_rems))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .child(value),
            )
            .child(Self::render_step_button(
                ids.1,
                "+",
                cx,
                move |ws, window, cx| step(ws, true, window, cx),
            ))
    }

    pub(super) fn render_step_button<F>(
        id: &'static str,
        label: &'static str,
        cx: &Context<'_, Self>,
        on_click: F,
    ) -> impl IntoElement
    where
        F: Fn(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    {
        let theme = cx.theme();
        let idle_surface = theme.secondary;
        let idle_text = theme.secondary_foreground;
        let hover_surface = theme.secondary_hover;

        div()
            .id(id)
            .px_2()
            .py_0p5()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .bg(idle_surface)
            .text_color(idle_text)
            .hover(move |s| s.bg(hover_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                on_click(this, window, cx);
            }))
            .child(label)
    }
}

/// Places the text of a settings row on the left and its control on the right.
///
/// The text keeps at least [`ROW_TEXT_MIN_REMS`]. A control that does not fit next to it moves
/// below it and is at most as wide as the row, so that long text inside the control wraps.
pub(crate) fn setting_row_layout(
    text: impl IntoElement + Styled,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x_3()
        .gap_y_1p5()
        .child(
            text.flex_1()
                .flex_basis(rems(ROW_TEXT_MIN_REMS))
                .min_w(px(0.0)),
        )
        .child(div().flex_shrink_0().max_w_full().child(control))
}

/// A group of buttons next to each other (such as [`CresoWorkspace::render_pill_choice`]
/// choices) that wraps onto more lines instead of running past its row.
pub(super) fn button_group() -> Div {
    div().flex().flex_row().flex_wrap().gap_1().max_w_full()
}

/// A text field of a settings row: `width_rems` wide, or as wide as the row when that is less.
pub(super) fn setting_field(width_rems: f32, input: impl IntoElement) -> Div {
    div().w(rems(width_rems)).max_w_full().child(input)
}

/// A [`setting_field`] with its button, which moves below the field when both do not fit.
pub(super) fn setting_field_with_button(field: Div, button: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .max_w_full()
        .child(field)
        .child(button)
}

/// The footer of Settings: `open` on the left and `done` on the right. When both do not fit on
/// one line, `done` moves below `open` and stays on the right. Neither is wider than the footer:
/// text that does not fit wraps.
pub(super) fn settings_footer_layout(
    open: impl IntoElement + Styled,
    done: impl IntoElement + Styled,
) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(open.max_w_full())
        .child(done.ml_auto().max_w_full())
}

#[cfg(test)]
mod tests;
