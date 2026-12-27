//! Provider list of the Pilot settings: order, priority, account, model, and thinking level of
//! each provider entry.

use std::rc::Rc;

use creso_agents::ALL_PROVIDERS;
use creso_pilot::PilotProvider;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, div, px};

use super::settings_editor::{PilotSettingsEditor, SettingsForm, block_reason};
use super::thinking_menu::thinking_button;
use super::{ModelCatalog, ModelChoice, live_catalog_menu};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::view_helpers::card;
use creso_ui_shared::view_helpers::muted;

/// Highest priority number the stepper offers (0 is the highest priority).
pub(super) const MAX_PRIORITY: u8 = 9;

/// The priority after one click on − (`up == false`) or + (`up == true`), kept in `0..=9`.
pub(super) fn step_priority(current: u8, up: bool) -> u8 {
    if up {
        current.saturating_add(1).min(MAX_PRIORITY)
    } else {
        current.saturating_sub(1)
    }
}

fn field(title: &'static str, control: impl IntoElement, cx: &gpui_kit::App) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_grow(1.)
        .flex_basis(px(200.))
        .min_w(px(0.))
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(title),
        )
        .child(control)
}

impl PilotSettingsEditor {
    pub(super) fn render_providers(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let count = form.draft.providers.len();
        let mut section = div().flex().flex_col().gap_3().child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    div()
                        .flex_grow(1.)
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(tr!("pilot.settings_providers.providers", count)),
                )
                .child(Self::add_provider_button(cx)),
        );
        if count == 0 {
            return section.child(muted(
                tr!("pilot.settings_providers.no_provider_yet_play_stays_disabled"),
                cx,
            ));
        }
        for (index, entry) in form.draft.providers.iter().enumerate() {
            section = section.child(
                card(cx)
                    .p_3()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_grow(1.)
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .child(format!(
                                        "{}. {}",
                                        index + 1,
                                        entry.provider.display_name()
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(tr!("pilot.settings_providers.priority")),
                                    )
                                    .child(Self::priority_stepper(index, entry.priority, cx)),
                            )
                            .child(Self::provider_actions(form, index, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(field("Account", Self::account_menu(index, entry, cx), cx))
                            .child(field("Model", Self::model_menu(index, entry, cx), cx))
                            .child(field("Thinking", Self::thinking_menu(index, entry, cx), cx)),
                    ),
            );
        }
        let help = tr!("pilot.settings_providers.priority_0_runs_first_equal_priorities");
        section.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(help),
        )
    }

    fn provider_actions(form: &SettingsForm, index: usize, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .items_center()
            .child(
                Button::new(("pilot-provider-up", index))
                    .xsmall()
                    .ghost()
                    .label("↑")
                    .tooltip(tr!(
                        "pilot.settings_providers.try_earlier_within_the_same_priority"
                    ))
                    .disabled(!form.draft.can_move_provider(index, true))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.move_provider(index, true, cx);
                    })),
            )
            .child(
                Button::new(("pilot-provider-down", index))
                    .xsmall()
                    .ghost()
                    .label("↓")
                    .tooltip(tr!(
                        "pilot.settings_providers.try_later_within_the_same_priority"
                    ))
                    .disabled(!form.draft.can_move_provider(index, false))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.move_provider(index, false, cx);
                    })),
            )
            .child(
                Button::new(("pilot-provider-remove", index))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Trash).xsmall())
                    .tooltip(tr!("common.remove"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.remove_provider(index, cx);
                    })),
            )
    }

    /// Priority of one provider row: − / number / +.
    fn priority_stepper(index: usize, priority: u8, cx: &Context<'_, Self>) -> Div {
        let step = move |up: bool| {
            cx.listener(move |view: &mut Self, _: &gpui_kit::ClickEvent, _, cx| {
                view.edit_draft(
                    |form| {
                        // The entry moves into its new priority group (sorted list).
                        if let Some(current) = form.draft.providers.get(index).map(|e| e.priority) {
                            form.draft
                                .set_provider_priority(index, step_priority(current, up));
                        }
                    },
                    cx,
                );
            })
        };
        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .items_center()
            .child(
                Button::new(("pilot-provider-priority-less", index))
                    .xsmall()
                    .ghost()
                    .label("−")
                    .tooltip(tr!("pilot.settings_providers.higher_priority_runs_earlier"))
                    .disabled(priority == 0)
                    .on_click(step(false)),
            )
            .child(
                div()
                    .min_w(px(24.))
                    .whitespace_nowrap()
                    .text_sm()
                    .text_center()
                    .child(priority.to_string()),
            )
            .child(
                Button::new(("pilot-provider-priority-more", index))
                    .xsmall()
                    .ghost()
                    .label("+")
                    .tooltip(tr!(
                        "pilot.settings_providers.lower_priority_used_when_the_ones"
                    ))
                    .disabled(priority >= MAX_PRIORITY)
                    .on_click(step(true)),
            )
    }

    /// Menu of all providers; unusable ones are disabled with the reason.
    fn add_provider_button(cx: &Context<'_, Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        Button::new("pilot-provider-add")
            .xsmall()
            .outline()
            .icon(Icon::new(LucideIcon::Bot).xsmall())
            .label(tr!("pilot.settings_providers.add_provider"))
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
                || String::from(tr!("pilot.settings_providers.active_account")),
                |(_, label)| label.clone(),
            );
        let view = cx.weak_entity();
        Button::new(("pilot-provider-account", index))
            .xsmall()
            .outline()
            .w_full()
            .min_w(px(0.0))
            .label(format!("{label} ▾"))
            .tooltip(tr!(
                "pilot.settings_providers.account_used_for_this_providers_runs",
                label
            ))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once((
                    None,
                    String::from(tr!("pilot.settings_providers.active_account")),
                ))
                .chain(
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
            .unwrap_or_else(|| String::from(tr!("pilot.settings_providers.default_model")));
        let fill = Rc::new(
            move |mut menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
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
                    let text = choice.map_or_else(
                        || String::from(tr!("pilot.settings_providers.default_model")),
                        |c| c.label,
                    );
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
                        String::from(tr!("pilot.settings_providers.loading_models"))
                    } else if let Some(err) = known.error {
                        tr!("pilot.settings_providers.could_not_load_models", err)
                    } else {
                        tr!(
                            "pilot.settings_providers.reported_no_models",
                            provider = provider.display_name()
                        )
                    };
                    menu = menu.item(PopupMenuItem::new(note).disabled(true));
                }
                menu
            },
        );
        Button::new(("pilot-provider-model", index))
            .xsmall()
            .outline()
            .w_full()
            .min_w(px(0.0))
            .tooltip(tr!("pilot.settings_providers.model", label))
            .label(format!("{label} ▾"))
            .dropdown_menu(move |menu, window, cx| {
                live_catalog_menu(menu, Some(provider), window, cx, &fill)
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
            tr!("pilot.settings_providers.thinking_level_for_this_providers_runs"),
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

#[cfg(test)]
mod tests {
    use super::{account_label, step_priority};

    #[test]
    fn priority_steps_stay_between_zero_and_nine() {
        assert_eq!(step_priority(0, false), 0);
        assert_eq!(step_priority(0, true), 1);
        assert_eq!(step_priority(3, false), 2);
        assert_eq!(step_priority(9, true), 9);
        assert_eq!(step_priority(200, true), 9);
    }

    #[test]
    fn account_labels_add_the_hint_once() {
        assert_eq!(account_label("Work", Some("me@x.dev")), "Work (me@x.dev)");
        assert_eq!(account_label("Work", Some("Work")), "Work");
        assert_eq!(account_label("Default", None), "Default");
    }
}
