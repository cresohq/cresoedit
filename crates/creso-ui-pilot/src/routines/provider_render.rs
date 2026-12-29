//! Provider, account, model, and thinking pickers of the routine form.

use std::rc::Rc;

use creso_agents::ProviderId;
use creso_kit::component::Sizable;
use creso_kit::component::button::Button;
use creso_kit::component::menu::DropdownMenu;
use creso_kit::{Context, Div, IntoElement, ParentElement, Styled, div, px};
use creso_ui_agents::editor::AppChats as _;

use super::form::RoutineForm;
use super::view::RoutinesView;
use crate::pilot::ModelCatalog;
use crate::pilot::entry_menus::{self, OnPick, provider_items};
use crate::pilot::thinking_menu::thinking_button;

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
        let on_pick: OnPick<ProviderId> = Rc::new(move |provider, cx| {
            ModelCatalog::ensure(provider, &mut cx.chats());
            let _ = view.update(cx, |view, cx| {
                view.edit_form(|form| form.pick_provider(provider), cx);
            });
        });
        Button::new("routine-provider")
            .xsmall()
            .outline()
            .label(format!("{} ▾", current.display_name()))
            .tooltip(tr!("routines.provider_render.agent_that_runs_the_routine"))
            .dropdown_menu(move |menu, _, cx| provider_items(menu, Some(current), cx, &on_pick))
    }

    fn account_menu(form: &RoutineForm, cx: &Context<'_, Self>) -> impl IntoElement {
        entry_menus::account_menu(
            picker_button("routine-account"),
            form.provider.provider,
            form.provider.profile_id.clone(),
            |label| tr!("routines.provider_render.account_used_for_the_runs", label),
            Self::form_setter(|form, id| form.provider.profile_id = id, cx),
            cx,
        )
    }

    fn model_menu(form: &RoutineForm, cx: &Context<'_, Self>) -> impl IntoElement {
        entry_menus::model_menu(
            picker_button("routine-model"),
            form.provider.provider,
            form.provider.model.clone(),
            |_, known| {
                known
                    .loading
                    .then(|| String::from(tr!("pilot.settings_providers.loading_models")))
            },
            Self::form_setter(|form, id| form.provider.model = id, cx),
        )
    }

    /// Changes the open form to the picked value.
    fn form_setter<T: 'static>(set: fn(&mut RoutineForm, T), cx: &Context<'_, Self>) -> OnPick<T> {
        let view = cx.weak_entity();
        Rc::new(move |value, cx| {
            let _ = view.update(cx, |view, cx| view.edit_form(|form| set(form, value), cx));
        })
    }

    fn thinking_menu(form: &RoutineForm, cx: &Context<'_, Self>) -> impl IntoElement {
        thinking_button(
            "routine-thinking",
            Some(form.provider.provider),
            form.provider.model.clone(),
            form.provider.thinking.clone(),
            tr!("routines.provider_render.thinking_level_for_the_runs"),
            true,
            Self::form_setter(|form, thinking| form.provider.thinking = thinking, cx),
        )
    }
}

fn picker_button(id: &'static str) -> Button {
    Button::new(id).xsmall().outline().min_w(px(0.0))
}
