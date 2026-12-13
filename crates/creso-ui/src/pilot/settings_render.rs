//! Layout of the Pilot settings: a width-limited column of sections, each row with a label and
//! explanation on the left and its control on the right.

use std::rc::Rc;

use creso_agents::ALL_PROVIDERS;
use creso_pilot::{FinishMode, PLACEHOLDERS, PilotProvider};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable};
use gpui_kit::{
    App, Context, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px,
};

use super::PilotProject;
use super::choices::ModelChoice;
use super::models::ModelCatalog;
use super::thinking_menu::thinking_button;
use super::view::PilotView;
use super::view_settings::{SettingsForm, block_reason};
use crate::app_state::SharedAgentProfiles;
use crate::pull_requests::ui::{card, muted};

/// Widest the settings column grows on large screens.
const MAX_WIDTH_PX: f32 = 760.0;
/// Width of the label column.
const LABEL_WIDTH_PX: f32 = 230.0;
/// Online documentation of Creso Pilot and the PR view.
pub(super) const DOCS_URL: &str =
    "https://github.com/cresohq/cresoedit/blob/main/docs/creso-pilot.md";

/// One labeled row: label and explanation left, control right.
fn row(
    label: &'static str,
    description: impl Into<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_4()
        .py_1()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .w(px(LABEL_WIDTH_PX))
                .child(div().text_sm().child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(description.into()),
                ),
        )
        .child(div().flex().flex_1().min_w(px(0.0)).child(control))
}

/// Titled card holding a group of rows.
fn section(title: &'static str, cx: &App) -> Div {
    card(cx).gap_1().p_3().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .pb_1()
            .child(title),
    )
}

impl PilotView {
    pub(super) fn render_settings(
        &self,
        form: &SettingsForm,
        pilot: &PilotProject,
        cx: &Context<'_, Self>,
    ) -> Div {
        let project = pilot
            .project
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .max_w(px(MAX_WIDTH_PX))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Settings for {project}")),
                    )
                    .child(docs_button("pilot-settings-docs"))
                    .child(Self::save_buttons("pilot-settings-top", cx)),
            )
            .child(Self::render_providers(form, cx))
            .child(self.render_issue_settings(form, cx))
            .child(Self::render_workflow_settings(pilot, cx))
            .child(Self::render_safety_settings(form, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(Self::save_buttons("pilot-settings-bottom", cx)),
            )
    }

    /// Cancel and Save, shown above and below the settings so saving needs no scrolling.
    fn save_buttons(id: &'static str, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .gap_1()
            .child(
                Button::new((id, 0_usize))
                    .small()
                    .ghost()
                    .label("Cancel")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.toggle_settings(window, cx);
                    })),
            )
            .child(
                Button::new((id, 1_usize))
                    .small()
                    .primary()
                    .label("Save")
                    .on_click(cx.listener(|view, _, _, cx| view.save_form(cx))),
            )
    }

    fn render_providers(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let count = form.draft.providers.len();
        let mut section = section("Providers", cx).child(muted(
            "Tried in this order. If one fails or hits its usage limit, the next one continues the same issue.",
            cx,
        ));
        if count == 0 {
            section = section.child(muted(
                "No provider yet. Play stays disabled until you add one.",
                cx,
            ));
        }
        for (index, entry) in form.draft.providers.iter().enumerate() {
            section = section.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .py_0p5()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .w(px(24.0))
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!("{}.", index + 1)),
                    )
                    .child(
                        div()
                            .w(px(140.0))
                            .text_sm()
                            .child(entry.provider.display_name()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap_1()
                            .child(Self::account_menu(index, entry, cx))
                            .child(Self::model_menu(index, entry, cx))
                            .child(Self::thinking_menu(index, entry, cx)),
                    )
                    .child(
                        Button::new(("pilot-provider-up", index))
                            .xsmall()
                            .ghost()
                            .label("↑")
                            .tooltip("Try earlier")
                            .disabled(index == 0)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.move_provider(index, true, cx);
                            })),
                    )
                    .child(
                        Button::new(("pilot-provider-down", index))
                            .xsmall()
                            .ghost()
                            .label("↓")
                            .tooltip("Try later")
                            .disabled(index + 1 >= count)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.move_provider(index, false, cx);
                            })),
                    )
                    .child(
                        Button::new(("pilot-provider-remove", index))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::Trash).xsmall())
                            .tooltip("Remove")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.remove_provider(index, cx);
                            })),
                    ),
            );
        }
        section.child(div().flex().pt_1().child(Self::add_provider_button(cx)))
    }

    /// Menu of all providers; unusable ones are disabled with the reason.
    fn add_provider_button(cx: &Context<'_, Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        Button::new("pilot-provider-add")
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Bot).xsmall())
            .label("Add provider ▾")
            .dropdown_menu(move |mut menu, _, cx| {
                for provider in ALL_PROVIDERS {
                    let reason = block_reason(provider, cx);
                    let label = reason.map_or_else(
                        || provider.display_name().to_owned(),
                        |reason| format!("{} — {reason}", provider.display_name()),
                    );
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .disabled(reason.is_some())
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.add_provider(provider, cx);
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn render_issue_settings(&self, form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let finish = form.draft.finish;
        let finish_button = |id: &'static str, mode: FinishMode| {
            Button::new(id)
                .xsmall()
                .ghost()
                .selected(finish == mode)
                .label(mode.label())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit_draft(|form| form.draft.finish = mode, cx);
                }))
        };
        section("Issues", cx)
            .child(row(
                "Pickup label",
                "Open issues with this label are worked on.",
                self.pickup_label_control(form, cx),
                cx,
            ))
            .child(row(
                "Base branch",
                "Worktrees start from it; PRs and merges target it.",
                Self::base_branch_menu(form, cx),
                cx,
            ))
            .child(row(
                "When an issue is done",
                "The agent opens a PR, or the Pilot merges once checks pass.",
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(finish_button("pilot-finish-pr", FinishMode::OpenPr))
                    .child(finish_button(
                        "pilot-finish-merge",
                        FinishMode::MergeIntoBase,
                    )),
                cx,
            ))
            .child(row(
                "Retry interval",
                "How often to try again when no provider is available.",
                Self::retry_stepper(form.draft.retry_minutes, cx),
                cx,
            ))
            .child(row(
                "Environment variables",
                "KEY=value per line for agent runs; {project} is the project folder.",
                div().w_full().child(Textarea::new(&form.env)),
                cx,
            ))
    }

    fn render_workflow_settings(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let custom = pilot.workflow.is_some();
        section("Workflow prompt", cx)
            .child(row(
                "Prompt",
                if custom {
                    "Custom: workflow.md in the project's Pilot folder."
                } else {
                    "Built-in default. Edit it to adapt it to this project."
                },
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        Button::new("pilot-workflow-edit")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::FileText).xsmall())
                            .label("Edit in editor")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.edit_workflow(window, cx);
                            })),
                    )
                    .child(
                        Button::new("pilot-workflow-reset")
                            .xsmall()
                            .ghost()
                            .label("Reset to default")
                            .disabled(!custom)
                            .on_click(cx.listener(|view, _, _, cx| view.reset_workflow(cx))),
                    ),
                cx,
            ))
            .child(muted(
                format!(
                    "Changes apply from the next issue. Placeholders: {}",
                    PLACEHOLDERS.join(" ")
                ),
                cx,
            ))
    }

    fn render_safety_settings(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let draft = &form.draft;
        section("Notifications and safety", cx)
            .child(row(
                "Desktop notifications",
                "When an issue ends, the queue is empty, or no provider is available.",
                Switch::new("pilot-notifications")
                    .small()
                    .checked(draft.notifications)
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        let on = *on;
                        view.edit_draft(|f| f.draft.notifications = on, cx);
                    })),
                cx,
            ))
            .child(row(
                "Full-auto confirmation",
                if draft.full_auto_confirmed {
                    "Confirmed for this project."
                } else {
                    "Asked before the first Play."
                },
                Button::new("pilot-revoke")
                    .xsmall()
                    .ghost()
                    .label("Revoke")
                    .disabled(!draft.full_auto_confirmed)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(|f| f.draft.full_auto_confirmed = false, cx);
                    })),
                cx,
            ))
    }

    fn retry_stepper(retry: u32, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                Button::new("pilot-retry-less")
                    .xsmall()
                    .ghost()
                    .label("−")
                    .disabled(retry <= 1)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(
                            |f| {
                                f.draft.retry_minutes =
                                    f.draft.retry_minutes.saturating_sub(1).max(1);
                            },
                            cx,
                        );
                    })),
            )
            .child(div().w(px(56.0)).text_sm().child(format!("{retry} min")))
            .child(
                Button::new("pilot-retry-more")
                    .xsmall()
                    .ghost()
                    .label("+")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(
                            |f| f.draft.retry_minutes = (f.draft.retry_minutes + 1).min(240),
                            cx,
                        );
                    })),
            )
    }

    /// Base branch: the repository default or one of its branches.
    fn base_branch_menu(form: &SettingsForm, cx: &Context<'_, Self>) -> impl IntoElement {
        let current = form.draft.base_branch.clone();
        let branches = form.branches.clone();
        let view = cx.weak_entity();
        let label = current
            .clone()
            .unwrap_or_else(|| String::from("Repository default branch"));
        Button::new("pilot-base-branch")
            .xsmall()
            .outline()
            .label(format!("{label} ▾"))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once(None)
                    .chain(branches.iter().flatten().map(|name| Some(name.clone())));
                for choice in choices {
                    let text = choice
                        .clone()
                        .unwrap_or_else(|| String::from("Repository default branch"));
                    let checked = choice == current;
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| {
                            let choice = choice.clone();
                            let _ = view.update(cx, |view, cx| {
                                view.edit_draft(|form| form.draft.base_branch = choice, cx);
                            });
                        },
                    ));
                }
                if branches.is_none() {
                    menu = menu.item(PopupMenuItem::new("Loading branches…").disabled(true));
                }
                menu
            })
    }

    /// Account (profile) of one provider row: the provider's active account or a fixed one.
    fn account_menu(
        index: usize,
        entry: &PilotProvider,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let provider = entry.provider;
        let current = entry.profile_id.clone();
        let profiles: Vec<(String, String)> =
            cx.try_global::<SharedAgentProfiles>()
                .map_or_else(Vec::new, |shared| {
                    shared
                        .config
                        .profiles_for(provider)
                        .into_iter()
                        .map(|p| {
                            (
                                p.id.clone(),
                                account_label(&p.label, p.account_hint.as_deref()),
                            )
                        })
                        .collect()
                });
        let label = current
            .as_ref()
            .and_then(|id| profiles.iter().find(|(pid, _)| pid == id))
            .map_or_else(
                || String::from("Active account"),
                |(_, label)| label.clone(),
            );
        let view = cx.weak_entity();
        Button::new(("pilot-provider-account", index))
            .xsmall()
            .outline()
            .flex_shrink(1.0)
            .min_w(px(0.0))
            .label(format!("{label} ▾"))
            .tooltip(format!("Account used for this provider's runs: {label}"))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once((None, String::from("Active account"))).chain(
                    profiles
                        .iter()
                        .map(|(id, label)| (Some(id.clone()), label.clone())),
                );
                for (id, text) in choices {
                    let checked = id == current;
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| {
                            let id = id.clone();
                            let _ = view.update(cx, |view, cx| {
                                view.edit_draft(
                                    |form| {
                                        if let Some(entry) = form.draft.providers.get_mut(index) {
                                            entry.profile_id = id;
                                        }
                                    },
                                    cx,
                                );
                            });
                        },
                    ));
                }
                menu
            })
    }

    /// Model of one provider row: the provider's default or a model its CLI reported.
    fn model_menu(index: usize, entry: &PilotProvider, cx: &Context<'_, Self>) -> impl IntoElement {
        let provider = entry.provider;
        let current = entry.model.clone();
        let view = cx.weak_entity();
        let label = current
            .clone()
            .unwrap_or_else(|| String::from("Default model"));
        Button::new(("pilot-provider-model", index))
            .xsmall()
            .outline()
            .flex_shrink(1.0)
            .min_w(px(0.0))
            .tooltip(format!("Model: {label}"))
            .label(format!("{label} ▾"))
            .dropdown_menu(move |mut menu, _, cx| {
                let known = ModelCatalog::menu(provider, cx);
                let mut choices: Vec<Option<ModelChoice>> = vec![None];
                choices.extend(known.choices.into_iter().map(Some));
                // Keep a saved model selectable even when the CLI did not report it.
                if let Some(saved) = current.as_ref()
                    && !choices.iter().flatten().any(|c| &c.id == saved)
                {
                    choices.push(Some(ModelChoice {
                        id: saved.clone(),
                        label: saved.clone(),
                    }));
                }
                let only_default = choices.len() == 1;
                for choice in choices {
                    let id = choice.as_ref().map(|c| c.id.clone());
                    let text = choice.map_or_else(|| String::from("Default model"), |c| c.label);
                    let checked = id == current;
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| {
                            let id = id.clone();
                            let _ = view.update(cx, |view, cx| {
                                view.edit_draft(
                                    |form| {
                                        if let Some(entry) = form.draft.providers.get_mut(index) {
                                            entry.model = id;
                                        }
                                    },
                                    cx,
                                );
                            });
                        },
                    ));
                }
                if only_default {
                    let note = if known.loading {
                        String::from("Loading models…")
                    } else if let Some(err) = known.error {
                        format!("Could not load models: {err}")
                    } else {
                        format!("{} reported no models", provider.display_name())
                    };
                    menu = menu.item(PopupMenuItem::new(note).disabled(true));
                }
                menu
            })
    }

    /// Thinking level of one provider row: "Default" or a level its CLI reported.
    fn thinking_menu(
        index: usize,
        entry: &PilotProvider,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let view = cx.weak_entity();
        thinking_button(
            ("pilot-provider-thinking", index),
            Some(entry.provider),
            entry.model.clone(),
            entry.thinking.clone(),
            "Thinking level for this provider's runs",
            true,
            Rc::new(move |thinking, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.edit_draft(
                        |form| {
                            if let Some(entry) = form.draft.providers.get_mut(index) {
                                entry.thinking = thinking;
                            }
                        },
                        cx,
                    );
                });
            }),
        )
    }
}

/// `Work (me@example.com)` or just `Work`.
pub(crate) fn account_label(label: &str, hint: Option<&str>) -> String {
    hint.filter(|hint| !hint.trim().is_empty() && *hint != label)
        .map_or_else(|| label.to_owned(), |hint| format!("{label} ({hint})"))
}

/// "Docs" button opening the Pilot and PR view documentation.
pub(crate) fn docs_button(id: &'static str) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(Icon::new(LucideIcon::Info).xsmall())
        .label("Docs")
        .tooltip("How Creso Pilot and the pull request view work")
        .on_click(|_, _, cx| cx.open_url(DOCS_URL))
}

#[cfg(test)]
mod tests {
    use super::account_label;

    #[test]
    fn account_labels_add_the_hint_once() {
        assert_eq!(account_label("Work", Some("me@x.dev")), "Work (me@x.dev)");
        assert_eq!(account_label("Work", Some("Work")), "Work");
        assert_eq!(account_label("Default", None), "Default");
    }
}
