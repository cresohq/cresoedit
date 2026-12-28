//! Preview colors without modifying any persisted preference until confirmation.
use crate::{app_state, modals::ActiveModal, theme::Scheme, workspace::CresoWorkspace};
use creso_kit::component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
};
use creso_kit::{
    AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, px, relative, rems,
};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

impl CresoWorkspace {
    pub(crate) fn open_theme_picker(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if matches!(self.modal.active, Some(ActiveModal::ThemePicker { .. })) {
            self.dismiss_modal(window, cx);
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("app.theme_picker.find_a_color_theme"),
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.move_theme_selection(0, window, cx),
                InputEvent::PressEnter { .. } => {
                    if let Some(ActiveModal::ThemePicker {
                        selected: Some(id), ..
                    }) = &this.modal.active
                    {
                        this.confirm_theme_selection(id.clone(), window, cx);
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        input.update(cx, |state, cx| state.focus(window, cx));
        let selected = app_state::themes(cx)
            .get(&self.config.theme_id)
            .map(|_| self.config.theme_id.clone())
            .or_else(|| {
                app_state::themes(cx)
                    .matching("")
                    .first()
                    .map(|(id, _)| (*id).clone())
            });
        self.modal.active = Some(ActiveModal::ThemePicker {
            input,
            selected,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        });
        cx.notify();
    }

    fn confirm_theme_selection(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.modal.active = None;
        self.commit_theme(id, window, cx);
        self.dismiss_modal(window, cx);
    }

    pub(crate) fn cancel_theme_preview(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if matches!(self.modal.active, Some(ActiveModal::ThemePicker { .. })) {
            self.modal.active = None;
            self.refresh_appearance(window, cx);
        }
    }

    pub(crate) fn move_theme_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(ActiveModal::ThemePicker {
            input,
            selected,
            scroll,
            ..
        }) = &mut self.modal.active
        else {
            return;
        };
        let query = input.read(cx).value().to_string();
        let choices = app_state::themes(cx).matching(&query);
        let index = if delta == 0 {
            0
        } else {
            choices
                .iter()
                .position(|(id, _)| Some(id.as_str()) == selected.as_deref())
                .unwrap_or_default()
                .saturating_add_signed(delta)
                .min(choices.len().saturating_sub(1))
        };
        *selected = choices.get(index).map(|(id, _)| (*id).clone());
        scroll.scroll_to_item(index);
        self.refresh_appearance(window, cx);
    }

    pub(crate) fn render_theme_picker(
        input: &Entity<InputState>,
        selected: Option<&str>,
        scroll: &ScrollHandle,
        cx: &Context<'_, Self>,
    ) -> impl creso_kit::IntoElement {
        let theme = cx.theme();
        let query = input.read(cx).value().to_string();
        let catalog = app_state::themes(cx);
        let choices = catalog.matching(&query);
        let mut list = div()
            .id("theme-results")
            .track_scroll(scroll)
            .overflow_y_scroll()
            .max_h(rems(18.))
            .flex()
            .flex_col();
        if choices.is_empty() {
            list = list.child(
                div()
                    .p_2()
                    .text_sm()
                    .child(tr!("app.theme_picker.no_matching_color_themes")),
            );
        }
        for (i, (id, entry)) in choices.into_iter().enumerate() {
            list = list.child(Self::theme_picker_row(
                i,
                id,
                entry,
                selected,
                catalog.origin(id),
                cx,
            ));
        }
        div()
            .id("theme-picker")
            .w(rems(30.))
            .max_w(relative(0.92))
            .max_h(relative(0.85))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(Input::new(input))
            .child(list)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("app.theme_picker.preview_apply_esc_cancel")),
            )
    }

    fn theme_picker_row(
        index: usize,
        id: &str,
        entry: &Scheme,
        selected: Option<&str>,
        origin: Option<&'static str>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let swatches = entry
            .swatches
            .into_iter()
            .fold(div().flex().gap_0p5(), |swatches: Div, color| {
                swatches.child(div().size(px(12.)).rounded_sm().bg(color))
            });
        let chosen = id.to_owned();
        let bg = if selected == Some(id) {
            theme.sidebar_accent
        } else {
            theme.popover
        };
        let mut badges = div().flex().gap_1().items_center().child(
            div()
                .text_xs()
                .rounded_sm()
                .px_1()
                .bg(theme.secondary)
                .text_color(theme.secondary_foreground)
                .child(creso_i18n::library_text(entry.category.label())),
        );
        if let Some(origin) = origin {
            badges = badges.child(
                div()
                    .text_xs()
                    .rounded_sm()
                    .px_1()
                    .bg(theme.secondary)
                    .text_color(theme.secondary_foreground)
                    .child(origin),
            );
        }
        div()
            .id(("theme-result", index))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .bg(bg)
            .text_sm()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.confirm_theme_selection(chosen.clone(), window, cx);
            }))
            .child(swatches)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .child(entry.config.name.clone()),
            )
            .child(badges)
    }
}
