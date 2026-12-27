//! Provider, account, model, and thinking pickers of the routine form.

use std::rc::Rc;

use creso_agents::ALL_PROVIDERS;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, div, px};

use super::form::RoutineForm;
use super::view::RoutinesView;
use crate::pilot::thinking_menu::thinking_button;
use crate::pilot::{ModelCatalog, account_label, block_reason, live_catalog_menu};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl RoutinesView {
    /// Edits the open form and redraws.
    pub(super) fn edit_form(
        &mut self,
        edit: impl FnOnce(&mut RoutineForm),
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(form) = self.form.as_mut() {
            edit(form);
            cx.notify();
        }
    }

    pub(super) fn render_provider_pickers(form: &RoutineForm, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .child(Self::provider_menu(form, cx))
            .child(Self::account_menu(form, cx))
            .child(Self::model_menu(form, cx))
            .child(Self::thinking_menu(form, cx))
    }

    fn provider_menu(form: &RoutineForm, cx: &Context<'_, Self>) -> impl IntoElement {
        let current = form.provider.provider;
        let view = cx.weak_entity();
        Button::new("routine-provider")
            .xsmall()
            .outline()
            .label(format!("{} ▾", current.display_name()))
            .tooltip(tr!("routines.provider_render.agent_that_runs_the_routine"))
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
                            .checked(provider == current)
                            .disabled(reason.is_some())
                            .on_click(move |_, _, cx| {
                                ModelCatalog::ensure(provider, cx);
                                let _ = view.update(cx, |view, cx| {
                                    view.edit_form(|form| form.pick_provider(provider), cx);
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn account_menu(form: &RoutineForm, cx: &Context<'_, Self>) -> impl IntoElement {
        let provider = form.provider.provider;
        let current = form.provider.profile_id.clone();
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
                || String::from(tr!("routines.provider_render.active_account")),
                |(_, label)| label.clone(),
            );
        let view = cx.weak_entity();
        Button::new("routine-account")
            .xsmall()
            .outline()
            .min_w(px(0.0))
            .label(format!("{label} ▾"))
            .tooltip(tr!(
                "routines.provider_render.account_used_for_the_runs",
                label
            ))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once((
                    None,
                    String::from(tr!("routines.provider_render.active_account")),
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
                                view.edit_form(|form| form.provider.profile_id = id, cx);
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn model_menu(form: &RoutineForm, cx: &Context<'_, Self>) -> impl IntoElement {
        let provider = form.provider.provider;
        let current = form.provider.model.clone();
        let label = current
            .clone()
            .unwrap_or_else(|| String::from(tr!("routines.provider_render.default_model")));
        let view = cx.weak_entity();
        let fill = Rc::new(
            move |mut menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
                let known = ModelCatalog::menu(provider, cx);
                let mut choices: Vec<(Option<String>, String)> = vec![(
                    None,
                    String::from(tr!("routines.provider_render.default_model")),
                )];
                choices.extend(known.choices.into_iter().map(|c| (Some(c.id), c.label)));
                // Keep a saved model selectable even when the CLI did not report it.
                if let Some(saved) = current.as_ref()
                    && !choices.iter().any(|(id, _)| id.as_ref() == Some(saved))
                {
                    choices.push((Some(saved.clone()), saved.clone()));
                }
                let only_default = choices.len() == 1;
                for (id, text) in choices {
                    let checked = id == current;
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| {
                            let id = id.clone();
                            let _ = view.update(cx, |view, cx| {
                                view.edit_form(|form| form.provider.model = id, cx);
                            });
                        },
                    ));
                }
                if only_default && known.loading {
                    menu = menu.item(
                        PopupMenuItem::new(tr!("routines.provider_render.loading_models"))
                            .disabled(true),
                    );
                }
                menu
            },
        );
        Button::new("routine-model")
            .xsmall()
            .outline()
            .min_w(px(0.0))
            .label(format!("{label} ▾"))
            .tooltip(tr!("routines.provider_render.model", label))
            .dropdown_menu(move |menu, window, cx| {
                live_catalog_menu(menu, Some(provider), window, cx, &fill)
            })
    }

    fn thinking_menu(form: &RoutineForm, cx: &Context<'_, Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        thinking_button(
            "routine-thinking",
            Some(form.provider.provider),
            form.provider.model.clone(),
            form.provider.thinking.clone(),
            tr!("routines.provider_render.thinking_level_for_the_runs"),
            true,
            Rc::new(move |thinking, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.edit_form(|form| form.provider.thinking = thinking, cx);
                });
            }),
        )
    }
}
