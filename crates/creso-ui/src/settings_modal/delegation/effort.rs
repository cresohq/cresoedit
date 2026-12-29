//! Reasoning effort of an allowed agent: the provider's default or a level its CLI reported.

use std::rc::Rc;

use creso_agents::ProviderId;
use creso_agents::thinking::{menu_choices, resolve_thinking, thinking_choices};
use creso_core::agent_delegation::DelegationTarget;
use creso_core::thinking::ThinkingLevel;
use creso_kit::component::Sizable as _;
use creso_kit::component::button::Button;
use creso_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use creso_kit::{AnyElement, App, Context, IntoElement as _};
use creso_ui_agents::editor::AppChats as _;

use super::change_target;
use crate::pilot::{ModelCatalog, known_catalog_menu};
use crate::workspace::CresoWorkspace;

/// The saved effort as the provider offers it for the model, or `None` when it does not: the
/// subagent then runs with the default.
fn active(
    provider: ProviderId,
    model: Option<&str>,
    saved: Option<&ThinkingLevel>,
    cx: &App,
) -> Option<ThinkingLevel> {
    let known = ModelCatalog::thought_options(provider, model, &cx.chats_ref());
    resolve_thinking(None, Some(saved?), &known)
}

pub(super) fn menu(
    index: usize,
    provider: ProviderId,
    target: &DelegationTarget,
    cx: &Context<'_, CresoWorkspace>,
) -> AnyElement {
    let saved = target.effort.clone();
    let model = target.model.clone();
    // Without a saved effort, nothing is read here.
    let shown = saved
        .as_ref()
        .and_then(|saved| active(provider, model.as_deref(), Some(saved), cx));
    let label = shown.map_or_else(
        || String::from(tr!("settings.delegation.default_effort")),
        |level| tr!("settings.delegation.effort", value = level.label()),
    );
    let workspace = cx.weak_entity();
    let fill = Rc::new(
        move |mut menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
            let options =
                ModelCatalog::thought_options(provider, model.as_deref(), &cx.chats_ref());
            let known = thinking_choices(&options);
            let nothing_known = known.is_empty();
            let current = active(provider, model.as_deref(), saved.as_ref(), cx);
            for choice in menu_choices(known, current.as_ref()) {
                let (level, text) = choice.map_or_else(
                    || {
                        (
                            None,
                            String::from(tr!("settings.delegation.default_effort")),
                        )
                    },
                    |choice| (Some(choice.thinking), choice.label),
                );
                let workspace = workspace.clone();
                menu = menu.item(PopupMenuItem::new(text).checked(level == current).on_click(
                    move |_, _, cx| {
                        // The window may be closed by now.
                        let _ = workspace.update(cx, |ws, cx| {
                            let level = level.clone();
                            change_target(ws, index, cx, |target| target.effort = level);
                        });
                    },
                ));
            }
            if nothing_known {
                let note = if ModelCatalog::is_loading(provider, &cx.chats_ref()) {
                    String::from(tr!("settings.delegation.loading_efforts"))
                } else if ModelCatalog::menu(provider, &cx.chats_ref())
                    .choices
                    .is_empty()
                {
                    String::from(tr!("settings.delegation.no_efforts_known"))
                } else {
                    tr!(
                        "settings.delegation.reported_no_efforts",
                        provider = provider.display_name()
                    )
                };
                menu = menu.item(PopupMenuItem::new(note).disabled(true));
            }
            menu
        },
    );
    Button::new(("settings-delegation-effort", index))
        .xsmall()
        .outline()
        .label(format!("{label} ▾"))
        .dropdown_menu(move |menu, window, cx| {
            known_catalog_menu(menu, provider, window, cx, &fill)
        })
        .into_any_element()
}
