//! Provider, account, and model menus of one provider entry, shared by the Pilot's settings and
//! the routine form.

use std::rc::Rc;

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_kit::component::button::Button;
use creso_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use creso_kit::{App, Context, IntoElement};
use creso_ui_agents::editor::AppChats as _;
use creso_ui_agents::model_catalog::ModelMenu;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

use super::{ModelCatalog, ModelChoice, block_reason, live_catalog_menu};

/// Called with the picked value. An account or model is `None` for the provider's active or
/// default one.
pub(crate) type OnPick<T = Option<String>> = Rc<dyn Fn(T, &mut App)>;

/// Adds all providers to `menu`; unusable ones are disabled with the reason.
pub(crate) fn provider_items(
    mut menu: PopupMenu,
    current: Option<ProviderId>,
    cx: &App,
    on_pick: &OnPick<ProviderId>,
) -> PopupMenu {
    for provider in ALL_PROVIDERS {
        let reason = block_reason(provider, cx);
        let label = reason.map_or_else(
            || provider.display_name().to_owned(),
            |reason| format!("{} — {reason}", provider.display_name()),
        );
        let on_pick = Rc::clone(on_pick);
        menu = menu.item(
            PopupMenuItem::new(label)
                .checked(current == Some(provider))
                .disabled(reason.is_some())
                .on_click(move |_, _, cx| on_pick(provider, cx)),
        );
    }
    menu
}

/// Account (profile) of an entry: the provider's active account or a fixed one.
pub(crate) fn account_menu(
    button: Button,
    provider: ProviderId,
    current: Option<String>,
    tooltip: fn(&str) -> String,
    on_pick: OnPick,
    cx: &App,
) -> impl IntoElement + use<> {
    let active = tr!("pilot.settings_providers.active_account");
    let mut choices = vec![(None, String::from(active))];
    if let Some(shared) = cx.try_global::<SharedAgentProfiles>() {
        choices.extend(shared.config.profiles_for(provider).into_iter().map(|p| {
            let label = account_label(&p.label, p.account_hint.as_deref());
            (Some(p.id.clone()), label)
        }));
    }
    let label = choices
        .iter()
        .find(|(id, _)| *id == current)
        .map_or(active, |(_, label)| label.as_str());
    button
        .label(format!("{label} ▾"))
        .tooltip(tooltip(label))
        .dropdown_menu(move |menu, _, _| pick_items(menu, &choices, current.as_ref(), &on_pick))
}

/// Model of an entry: the provider's default or a model its CLI reported. `note` explains a list
/// without models.
pub(crate) fn model_menu(
    button: Button,
    provider: ProviderId,
    current: Option<String>,
    note: fn(ProviderId, ModelMenu) -> Option<String>,
    on_pick: OnPick,
) -> impl IntoElement {
    let default = tr!("pilot.settings_providers.default_model");
    let label = current.clone().unwrap_or_else(|| String::from(default));
    let fill = Rc::new(move |menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
        let mut known = ModelCatalog::menu(provider, &cx.chats_ref());
        let choices = model_choices(std::mem::take(&mut known.choices), current.as_deref());
        let only_default = choices.len() == 1;
        let menu = pick_items(menu, &choices, current.as_ref(), &on_pick);
        match note(provider, known) {
            Some(note) if only_default => menu.item(PopupMenuItem::new(note).disabled(true)),
            _ => menu,
        }
    });
    button
        .label(format!("{label} ▾"))
        .tooltip(tr!("pilot.settings_providers.model", label))
        .dropdown_menu(move |menu, window, cx| {
            live_catalog_menu(menu, Some(provider), window, cx, &fill)
        })
}

/// "Default model", the models the CLI reported, and a saved one it did not report.
fn model_choices(known: Vec<ModelChoice>, saved: Option<&str>) -> Vec<(Option<String>, String)> {
    let missing = saved.filter(|saved| !known.iter().any(|choice| choice.id == *saved));
    let default = String::from(tr!("pilot.settings_providers.default_model"));
    std::iter::once((None, default))
        .chain(known.into_iter().map(|c| (Some(c.id), c.label)))
        .chain(missing.map(|saved| (Some(saved.to_owned()), saved.to_owned())))
        .collect()
}

fn pick_items(
    mut menu: PopupMenu,
    choices: &[(Option<String>, String)],
    current: Option<&String>,
    on_pick: &OnPick,
) -> PopupMenu {
    for (id, text) in choices {
        let on_pick = Rc::clone(on_pick);
        let checked = id.as_ref() == current;
        let id = id.clone();
        menu = menu.item(
            PopupMenuItem::new(text.clone())
                .checked(checked)
                .on_click(move |_, _, cx| on_pick(id.clone(), cx)),
        );
    }
    menu
}

/// `Work (me@example.com)` or just `Work`.
fn account_label(label: &str, hint: Option<&str>) -> String {
    hint.filter(|hint| !hint.trim().is_empty() && *hint != label)
        .map_or_else(|| label.to_owned(), |hint| format!("{label} ({hint})"))
}

#[cfg(test)]
mod tests {
    use super::{ModelChoice, account_label, model_choices};

    #[test]
    fn account_labels_add_the_hint_once() {
        assert_eq!(account_label("Work", Some("me@x.dev")), "Work (me@x.dev)");
        assert_eq!(account_label("Work", Some("Work")), "Work");
        assert_eq!(account_label("Default", None), "Default");
    }

    #[test]
    fn a_saved_model_stays_selectable() {
        let known = || {
            vec![ModelChoice {
                id: String::from("fast"),
                label: String::from("Fast"),
            }]
        };
        let ids = |saved| -> Vec<Option<String>> {
            let choices = model_choices(known(), saved);
            choices.into_iter().map(|(id, _)| id).collect()
        };
        let fast = Some(String::from("fast"));
        assert_eq!(ids(None), [None, fast.clone()]);
        assert_eq!(ids(Some("fast")), [None, fast.clone()]);
        assert_eq!(ids(Some("old")), [None, fast, Some(String::from("old"))]);
    }
}
