use crate::theme::pack_directory;
use crate::workspace::CresoWorkspace;
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};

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

    pub(super) fn render_switch<F>(
        id: &'static str,
        label: &'static str,
        active: bool,
        cx: &Context<'_, Self>,
        toggle: F,
    ) -> impl IntoElement
    where
        F: Fn(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    {
        gpui_kit::component::switch::Switch::new(id)
            .small()
            .checked(active)
            .accessibility_label(String::from(label))
            .on_change(cx.listener(move |ws, _, window, cx| toggle(ws, window, cx)))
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
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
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
                    ),
            )
            .child(div().flex_shrink_0().child(control))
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
