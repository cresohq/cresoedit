//! Rendering of the Settings → Environments editor.

use creso_projects::environments::{ENVIRONMENT_COLORS, EnvironmentSet, LaunchTargets};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Sizable, switch::Switch};
use gpui_kit::{
    Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px, rems,
};

use super::editor::{EnvironmentEditor, EnvironmentForm, swatch_color};
use super::registry::{self, EnvironmentLoad};

/// Indicator color of `hex` (`#RRGGBB`).
pub(crate) fn env_color(hex: &str) -> Hsla {
    let [r, g, b] = swatch_color(hex);
    gpui_kit::rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).into()
}

impl Render for EnvironmentEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let Some(project) = self
            .root
            .as_deref()
            .and_then(|root| registry::project(cx, root))
        else {
            return div().text_xs().text_color(muted).child("Loading…");
        };
        match &project.load {
            EnvironmentLoad::Loading => {
                return div().text_xs().text_color(muted).child("Loading…");
            }
            EnvironmentLoad::Failed(err) => {
                return div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(format!("Environments could not be read: {err}"));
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
            root = root.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("Select an environment to edit it."),
            );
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
                    .child("No environments yet. Create one or import a .env file; the file itself is never changed."),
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
                        row.child(div().text_xs().text_color(theme.danger).child("Production"))
                    })
                    .when(active, |row| {
                        row.child(div().text_xs().text_color(theme.primary).child("Active"))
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
                        .label("New Environment")
                        .on_click(cx.listener(|editor, _, window, cx| {
                            if editor.save_if_dirty(window, cx) {
                                editor.change(window, cx, |set| Ok(Some(set.add("Environment"))));
                            }
                        })),
                )
                .child(
                    Button::new("env-import")
                        .small()
                        .ghost()
                        .label("Import .env…")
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
                "Name",
                div().w(rems(16.0)).child(Input::new(&form.name).small()),
            ))
            .child(labeled("Color", Self::render_colors(form, cx)))
            .child(labeled("Use for", Self::render_targets(form.targets, cx)))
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
                        gpui_kit::component::tooltip::Tooltip::new(*name).build(window, cx)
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
                "New terminals",
                targets.terminals,
                |t, on| {
                    t.terminals = on;
                },
            ))
            .child(toggle(
                "env-target-tasks",
                "Tasks",
                targets.tasks,
                |t, on| t.tasks = on,
            ))
            .child(toggle(
                "env-target-agents",
                "AI agents",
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
                .child("Variables (values are used as written; nothing is expanded or run)"),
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
                    .child(div().w(rems(11.0)).flex_shrink_0().child(Input::new(&row.key).small()))
                    .child(div().flex_1().min_w_0().child(value))
                    .child(
                        Button::new(("env-var-secret", index))
                            .xsmall()
                            .when(!secret, ButtonVariants::ghost)
                            .label(if secret { "Secret" } else { "Plain" })
                            .tooltip(if secret {
                                "Masked and stored apart from the definitions. Click to make it plain."
                            } else {
                                "Click to mask the value and store it as a secret."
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
                            .tooltip("Remove variable")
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
                    .label("+ Add variable")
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
                    .label(if dirty { "Save" } else { "Saved" })
                    .on_click(cx.listener(|editor, _, window, cx| editor.save(window, cx))),
            )
            .when(dirty, |row| {
                row.child(
                    Button::new("env-revert")
                        .small()
                        .ghost()
                        .label("Revert")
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
                    .label(if active { "Stop using" } else { "Use" })
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        let target = (!active).then(|| use_id.clone());
                        editor.request_switch(target, window, cx);
                    })),
            )
            .child(
                Button::new("env-duplicate")
                    .small()
                    .ghost()
                    .label("Duplicate")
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
                        "Click again to remove"
                    } else {
                        "Remove"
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
