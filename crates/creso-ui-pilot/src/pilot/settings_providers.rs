//! Provider list of the Pilot settings: order, priority, account, model, and thinking level of
//! each provider entry.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use creso_agents::ProviderId;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::menu::DropdownMenu;
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::{Context, Div, IntoElement, ParentElement, Styled, div, px};
use creso_pilot::PilotProvider;

use super::entry_menus::{self, OnPick, provider_items};
use super::settings_editor::{PilotSettingsEditor, SettingsForm};
use super::thinking_menu::thinking_button;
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

fn field(title: &'static str, control: impl IntoElement, cx: &creso_kit::App) -> Div {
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
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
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
                                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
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
            cx.listener(move |view: &mut Self, _: &creso_kit::ClickEvent, _, cx| {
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
        let on_pick: OnPick<ProviderId> = Rc::new(move |provider, cx| {
            let _ = view.update(cx, |view, cx| view.add_provider(provider, cx));
        });
        Button::new("pilot-provider-add")
            .xsmall()
            .outline()
            .icon(Icon::new(LucideIcon::Bot).xsmall())
            .label(tr!("pilot.settings_providers.add_provider"))
            .dropdown_menu(move |menu, _, cx| {
                provider_items(menu, None, Path::new(""), cx, &on_pick)
            })
    }

    fn account_menu(
        index: usize,
        entry: &PilotProvider,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        entry_menus::account_menu(
            entry_button(("pilot-provider-account", index)),
            entry.provider,
            entry.profile_id.clone(),
            |label| {
                tr!(
                    "pilot.settings_providers.account_used_for_this_providers_runs",
                    label
                )
            },
            Self::entry_setter(index, |entry, id| entry.profile_id = id, cx),
            Path::new(""),
            cx,
        )
    }

    fn model_menu(index: usize, entry: &PilotProvider, cx: &Context<'_, Self>) -> impl IntoElement {
        entry_menus::model_menu(
            entry_button(("pilot-provider-model", index)),
            entry.provider,
            entry.model.clone(),
            |provider, known| {
                Some(if known.loading {
                    String::from(tr!("pilot.settings_providers.loading_models"))
                } else if let Some(err) = known.error {
                    tr!("pilot.settings_providers.could_not_load_models", err)
                } else {
                    tr!(
                        "pilot.settings_providers.reported_no_models",
                        provider = provider.display_name()
                    )
                })
            },
            Self::entry_setter(index, |entry, id| entry.model = id, cx),
            PathBuf::new(),
        )
    }

    /// Thinking level of one provider row: "Default" or a level its CLI reported.
    fn thinking_menu(
        index: usize,
        entry: &PilotProvider,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        thinking_button(
            ("pilot-provider-thinking", index),
            (Some(entry.provider), entry.model.clone()),
            entry.thinking.clone(),
            tr!("pilot.settings_providers.thinking_level_for_this_providers_runs"),
            true,
            Self::entry_setter(index, |entry, thinking| entry.thinking = thinking, cx),
            PathBuf::new(),
        )
    }

    /// Changes provider entry `index` of the draft to the picked value.
    fn entry_setter<T: 'static>(
        index: usize,
        set: fn(&mut PilotProvider, T),
        cx: &Context<'_, Self>,
    ) -> OnPick<T> {
        let view = cx.weak_entity();
        Rc::new(move |value, cx| {
            let _ = view.update(cx, |view, cx| {
                view.edit_draft(
                    |form| {
                        if let Some(entry) = form.draft.providers.get_mut(index) {
                            set(entry, value);
                        }
                    },
                    cx,
                );
            });
        })
    }
}

/// The button of an entry's account or model menu, as wide as its field.
fn entry_button(id: (&'static str, usize)) -> Button {
    Button::new(id).xsmall().outline().w_full().min_w(px(0.0))
}

#[cfg(test)]
mod tests {
    use super::step_priority;

    #[test]
    fn priority_steps_stay_between_zero_and_nine() {
        assert_eq!(step_priority(0, false), 0);
        assert_eq!(step_priority(0, true), 1);
        assert_eq!(step_priority(3, false), 2);
        assert_eq!(step_priority(9, true), 9);
        assert_eq!(step_priority(200, true), 9);
    }
}
