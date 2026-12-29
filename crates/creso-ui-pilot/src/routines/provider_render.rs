//! Provider, account, model, and thinking pickers of the routine form.

use creso_ui_agents::chats;
use std::path::Path;
use std::rc::Rc;

use creso_agents::ProviderId;
use creso_kit::component::Sizable;
use creso_kit::component::button::Button;
use creso_kit::component::menu::DropdownMenu;
use creso_kit::{Context, Div, IntoElement, ParentElement, Styled, div, px};

use super::form::RoutineForm;
use super::form_host::FormHost;
use crate::pilot::entry_menus::{self, OnPick, provider_items};
use crate::pilot::thinking_menu::thinking_button;

pub(super) fn render_provider_pickers<V: FormHost>(
    view: &V,
    form: &RoutineForm,
    cx: &Context<'_, V>,
) -> Div {
    let project = view.project_path(cx);
    let project = project.as_path();
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .child(provider_menu(form, project, cx))
        .child(account_menu(form, project, cx))
        .child(model_menu(form, project, cx))
        .child(thinking_menu(form, project, cx))
}

fn provider_menu<V: FormHost>(
    form: &RoutineForm,
    project: &Path,
    cx: &Context<'_, V>,
) -> impl IntoElement {
    let current = form.provider.provider;
    let at = project.to_path_buf();
    let view = cx.weak_entity();
    let menu_at = at.clone();
    let on_pick: OnPick<ProviderId> = Rc::new(move |provider, cx| {
        chats::load_models_at(&at, provider, cx);
        let _ = view.update(cx, |view, cx| {
            view.edit_form(|form, _| form.pick_provider(provider), cx);
        });
    });
    Button::new("routine-provider")
        .xsmall()
        .outline()
        .label(format!("{} ▾", current.display_name()))
        .tooltip(tr!("routines.provider_render.agent_that_runs_the_routine"))
        .dropdown_menu(move |menu, _, cx| {
            provider_items(menu, Some(current), &menu_at, cx, &on_pick)
        })
}

fn account_menu<V: FormHost>(
    form: &RoutineForm,
    project: &Path,
    cx: &Context<'_, V>,
) -> impl IntoElement {
    entry_menus::account_menu(
        picker_button("routine-account"),
        form.provider.provider,
        form.provider.profile_id.clone(),
        |label| tr!("routines.provider_render.account_used_for_the_runs", label),
        form_setter(|form, id| form.provider.profile_id = id, cx),
        project,
        cx,
    )
}

fn model_menu<V: FormHost>(
    form: &RoutineForm,
    project: &Path,
    cx: &Context<'_, V>,
) -> impl IntoElement {
    entry_menus::model_menu(
        picker_button("routine-model"),
        form.provider.provider,
        form.provider.model.clone(),
        |_, known| {
            known
                .loading
                .then(|| String::from(tr!("pilot.settings_providers.loading_models")))
        },
        form_setter(|form, id| form.provider.model = id, cx),
        project.to_path_buf(),
    )
}

/// Changes the open form to the picked value.
fn form_setter<T: 'static, V: FormHost>(
    set: fn(&mut RoutineForm, T),
    cx: &Context<'_, V>,
) -> OnPick<T> {
    let view = cx.weak_entity();
    Rc::new(move |value, cx| {
        let _ = view.update(cx, |view, cx| {
            view.edit_form(|form, _| set(form, value), cx);
        });
    })
}

fn thinking_menu<V: FormHost>(
    form: &RoutineForm,
    project: &Path,
    cx: &Context<'_, V>,
) -> impl IntoElement {
    thinking_button(
        "routine-thinking",
        (Some(form.provider.provider), form.provider.model.clone()),
        form.provider.thinking.clone(),
        tr!("routines.provider_render.thinking_level_for_the_runs"),
        true,
        form_setter(|form, thinking| form.provider.thinking = thinking, cx),
        project.to_path_buf(),
    )
}

fn picker_button(id: &'static str) -> Button {
    Button::new(id).xsmall().outline().min_w(px(0.0))
}
