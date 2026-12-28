//! Rendering of the Settings → Environments editor.

use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::Input;
use creso_kit::component::{ActiveTheme, Sizable, switch::Switch};
use creso_kit::{
    Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px, rems,
};
use creso_projects::environments::{ENVIRONMENT_COLORS, EnvironmentSet, LaunchTargets};

use super::editor::{EnvironmentEditor, EnvironmentForm, swatch_color};
use super::registry::{self, EnvironmentLoad};

/// Indicator color of `hex` (`#RRGGBB`).
pub(crate) fn env_color(hex: &str) -> Hsla {
    let [r, g, b] = swatch_color(hex);
    creso_kit::rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).into()
}

impl Render for EnvironmentEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let Some(project) = self
            .root
            .as_deref()
            .and_then(|root| registry::project(cx, root))
        else {
            return div()
                .text_xs()
                .text_color(muted)
                .child(tr!("common.loading"));
        };
        match &project.load {
            EnvironmentLoad::Loading => {
                return div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("common.loading"));
            }
            EnvironmentLoad::Failed(err) => {
                return div().text_xs().text_color(cx.theme().danger).child(tr!(
                    "environments.shared.environments_could_not_be_read",
                    err
                ));
            }
            EnvironmentLoad::Loaded => {}
        }
        let set = project.set.clone();
        let save_error = project.save_error.clone();
        let mut root = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.render_list(&set, cx))
            .children(
                save_error.map(|err| div().text_xs().text_color(cx.theme().danger).child(err)),
            );
        if let Some(form) = &self.form {
            root = root.child(self.render_form(form, &set, cx));
        } else if !set.is_empty() {
            root = root.child(div().text_xs().text_color(muted).child(tr!(
                "environments.editor_view.select_an_environment_to_edit_it"
            )));
        }
        root
    }
}

impl EnvironmentEditor {
    fn render_list(&self, set: &EnvironmentSet, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let selected = self.form.as_ref().map(|form| form.id.as_str());
        let mut list = div().flex().flex_col().gap_1();
        if set.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!(
                        "environments.editor_view.no_environments_yet_create_one_or"
                    )),
            );
        }
        for (index, env) in set.environments.iter().enumerate() {
            let active = set.active.as_deref() == Some(env.id.as_str());
            let is_selected = selected == Some(env.id.as_str());
            let id = env.id.clone();
            list = list.child(
                div()
                    .id(("env-list-row", index))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2p5()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(if is_selected {
                        theme.secondary
                    } else {
                        theme.sidebar
                    })
                    .hover(|style| style.bg(theme.secondary_hover))
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        editor.open_from_list(&id, window, cx);
                    }))
                    .child(color_dot(&env.color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .child(env.name.clone()),
                    )
                    .when(env.is_production(), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(theme.danger)
                                .child(tr!("environments.editor_view.production")),
                        )
                    })
                    .when(active, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(theme.primary)
                                .child(tr!("environments.editor_view.active")),
                        )
                    }),
            );
        }
        list.child(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .pt_1()
                .child(
                    Button::new("env-new")
                        .small()
                        .label(tr!("environments.shared.new_environment"))
                        .on_click(cx.listener(|editor, _, window, cx| {
                            if editor.save_if_dirty(window, cx) {
                                editor.change(window, cx, |set| {
                                    Ok(Some(set.add(tr!("environments.shared.environment"))))
                                });
                            }
                        })),
                )
                .child(
                    Button::new("env-import")
                        .small()
                        .ghost()
                        .label(tr!("environments.shared.import_env"))
                        .on_click(cx.listener(|editor, _, window, cx| {
                            editor.import_dotenv(window, cx);
                        })),
                ),
        )
    }

    fn render_form(
        &self,
        form: &EnvironmentForm,
        set: &EnvironmentSet,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let dirty = self.is_dirty(cx);
        let active = set.active.as_deref() == Some(form.id.as_str());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2p5()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .child(labeled(
                tr!("environments.shared.name"),
                div().w(rems(16.0)).child(Input::new(&form.name).small()),
            ))
            .child(labeled(
                tr!("environments.editor_view.color"),
                Self::render_colors(form, cx),
            ))
            .child(labeled(
                tr!("environments.editor_view.use_for"),
                Self::render_targets(form.targets, cx),
            ))
            .child(Self::render_vars(form, cx))
            .children(
                form.error
                    .clone()
                    .map(|err| div().text_xs().text_color(theme.danger).child(err)),
            )
            .child(self.render_actions(form, active, dirty, cx))
    }

    fn render_colors(form: &EnvironmentForm, cx: &Context<'_, Self>) -> Div {
        let current = form.color.read(cx).value().to_string();
        let border = cx.theme().foreground;
        let mut row = div().flex().flex_row().items_center().gap_1();
        for (index, (name, hex)) in ENVIRONMENT_COLORS.iter().enumerate() {
            let chosen = current.trim().eq_ignore_ascii_case(hex);
            row = row.child(
                div()
                    .id(("env-color", index))
                    .size(px(16.0))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(env_color(hex))
                    .when(chosen, |dot| dot.border_2().border_color(border))
                    .tooltip(move |window, cx| {
                        creso_kit::component::tooltip::Tooltip::new(*name).build(window, cx)
                    })
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        editor.set_color(hex, window, cx);
                    })),
            );
        }
        row.child(div().w(rems(6.5)).child(Input::new(&form.color).small()))
    }

    fn render_targets(targets: LaunchTargets, cx: &Context<'_, Self>) -> Div {
        let toggle = |id: &'static str,
                      label: &'static str,
                      checked: bool,
                      apply: fn(&mut LaunchTargets, bool)| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    Switch::new(id)
                        .small()
                        .checked(checked)
                        .accessibility_label(String::from(label))
                        .on_change(cx.listener(move |editor, checked: &bool, _, cx| {
                            let mut next =
                                editor.form.as_ref().map_or(targets, |form| form.targets);
                            apply(&mut next, *checked);
                            editor.set_targets(next, cx);
                        })),
                )
                .child(div().text_xs().child(label))
        };
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_3()
            .child(toggle(
                "env-target-terminals",
                tr!("environments.editor_view.new_terminals"),
                targets.terminals,
                |t, on| {
                    t.terminals = on;
                },
            ))
            .child(toggle(
                "env-target-tasks",
                tr!("environments.editor_view.tasks"),
                targets.tasks,
                |t, on| t.tasks = on,
            ))
            .child(toggle(
                "env-target-agents",
                tr!("environments.editor_view.ai_agents"),
                targets.agents,
                |t, on| {
                    t.agents = on;
                },
            ))
    }

    fn render_vars(form: &EnvironmentForm, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut list = div().flex().flex_col().gap_1().child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!(
                    "environments.editor_view.variables_values_are_used_as_written"
                )),
        );
        for (index, row) in form.rows.iter().enumerate() {
            let secret = row.secret;
            let value = if secret {
                Input::new(&row.value).small().mask_toggle()
            } else {
                Input::new(&row.value).small()
            };
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(rems(11.0))
                            .flex_shrink_0()
                            .child(Input::new(&row.key).small()),
                    )
                    .child(div().flex_1().min_w_0().child(value))
                    .child(
                        Button::new(("env-var-secret", index))
                            .xsmall()
                            .when(!secret, ButtonVariants::ghost)
                            .label(if secret {
                                tr!("environments.editor_view.secret")
                            } else {
                                tr!("environments.editor_view.plain")
                            })
                            .tooltip(if secret {
                                tr!("environments.editor_view.masked_and_stored_apart_from_the")
                            } else {
                                tr!("environments.editor_view.click_to_mask_the_value_and")
                            })
                            .on_click(cx.listener(move |editor, _, window, cx| {
                                editor.toggle_secret(index, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("env-var-remove", index))
                            .xsmall()
                            .ghost()
                            .label("×")
                            .tooltip(tr!("environments.editor_view.remove_variable"))
                            .on_click(cx.listener(move |editor, _, _, cx| {
                                editor.remove_row(index, cx);
                            })),
                    ),
            );
        }
        list.child(
            div().child(
                Button::new("env-var-add")
                    .xsmall()
                    .ghost()
                    .label(tr!("environments.editor_view.add_variable"))
                    .on_click(cx.listener(|editor, _, window, cx| editor.add_row(window, cx))),
            ),
        )
    }

    fn render_actions(
        &self,
        form: &EnvironmentForm,
        active: bool,
        dirty: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let id = form.id.clone();
        let confirming = self.confirm_remove.as_deref() == Some(form.id.as_str());
        let use_id = id.clone();
        let duplicate_id = id.clone();
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(
                Button::new("env-save")
                    .small()
                    .primary()
                    .label(if dirty {
                        tr!("common.save")
                    } else {
                        tr!("environments.editor_view.saved")
                    })
                    .on_click(cx.listener(|editor, _, window, cx| editor.save(window, cx))),
            )
            .when(dirty, |row| {
                row.child(
                    Button::new("env-revert")
                        .small()
                        .ghost()
                        .label(tr!("environments.editor_view.revert"))
                        .on_click(cx.listener(move |editor, _, window, cx| {
                            let id = editor.form.as_ref().map(|form| form.id.clone());
                            editor.select(id.as_deref(), window, cx);
                        })),
                )
            })
            .child(
                Button::new("env-use")
                    .small()
                    .ghost()
                    .label(if active {
                        tr!("environments.editor_view.stop_using")
                    } else {
                        tr!("environments.editor_view.use")
                    })
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        let target = (!active).then(|| use_id.clone());
                        editor.request_switch(target, window, cx);
                    })),
            )
            .child(
                Button::new("env-duplicate")
                    .small()
                    .ghost()
                    .label(tr!("environments.editor_view.duplicate"))
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        if editor.save_if_dirty(window, cx) {
                            let source = duplicate_id.clone();
                            editor.change(window, cx, move |set| set.duplicate(&source).map(Some));
                        }
                    })),
            )
            .child(
                Button::new("env-remove")
                    .small()
                    .ghost()
                    .label(if confirming {
                        tr!("environments.editor_view.click_again_to_remove")
                    } else {
                        tr!("common.remove")
                    })
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        if editor.confirm_remove.as_deref() == Some(id.as_str()) {
                            let target = id.clone();
                            editor
                                .change(window, cx, move |set| set.remove(&target).map(|()| None));
                        } else {
                            editor.confirm_remove = Some(id.clone());
                            cx.notify();
                        }
                    })),
            )
    }
}

/// Small round color marker of an environment.
pub(crate) fn color_dot(hex: &str) -> Div {
    div()
        .size(px(8.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(env_color(hex))
}

fn labeled(label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(div().w(rems(4.5)).flex_shrink_0().text_xs().child(label))
        .child(control)
}
