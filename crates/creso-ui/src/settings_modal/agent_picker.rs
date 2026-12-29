//! Settings → Agents controls for background tasks: the agent pills of the Commit message agent
//! and the Inline edit agent, and the Inline edit model menu.

use std::rc::Rc;

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_kit::component::button::Button;
use creso_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use creso_kit::component::tooltip::Tooltip;
use creso_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use creso_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use creso_ui_agents::editor::AppChats as _;

use crate::pilot::{ModelCatalog, live_catalog_menu};
use crate::workspace::CresoWorkspace;
use creso_ui_chat::provider_icon;

/// Stores the picked provider (`None` = Auto) in the config.
pub(super) type SelectAgent =
    fn(&mut CresoWorkspace, Option<ProviderId>, &mut Context<'_, CresoWorkspace>);

/// "Auto" plus one pill per installed and enabled provider; `current` is the stored id.
pub(super) fn agent_pills(
    ws: &CresoWorkspace,
    id: &'static str,
    current: &str,
    select: SelectAgent,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let active_surface = theme.primary;
    let active_text = theme.primary_foreground;
    let idle_surface = theme.secondary;
    let idle_text = theme.secondary_foreground;
    let hover_surface = theme.secondary_hover;
    // Match Auto text pills and icon pills to one shared size.
    let pill_min_h = rems(1.875);
    let pill_min_w = rems(2.5);
    let pill = |element_id, active: bool| {
        div()
            .id(element_id)
            .flex()
            .items_center()
            .justify_center()
            .px_2p5()
            .min_h(pill_min_h)
            .min_w(pill_min_w)
            .rounded_sm()
            .cursor_pointer()
            .bg(if active { active_surface } else { idle_surface })
            .hover(move |s| {
                s.bg(if active {
                    active_surface
                } else {
                    hover_surface
                })
            })
    };

    let auto_active = current.is_empty();
    let mut pills = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .items_center()
        .child(
            pill((id, usize::MAX), auto_active)
                .text_xs()
                .text_color(if auto_active { active_text } else { idle_text })
                .on_click(cx.listener(move |this, _, _, cx| select(this, None, cx)))
                .child(tr!("settings.agent_picker.auto")),
        );
    for (index, provider) in ALL_PROVIDERS.into_iter().enumerate() {
        if !ws
            .chat()
            .agent_state(cx)
            .profiles
            .is_provider_enabled(provider)
            || !ws.chat().is_cli_installed(provider, cx)
        {
            continue;
        }
        let tooltip = provider.display_name();
        pills = pills.child(
            pill((id, index), current == provider.as_str())
                .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| select(this, Some(provider), cx)))
                .child(provider_icon(provider)),
        );
    }
    pills
}

/// The Inline edit model menu: the provider's small fast model, or a model its CLI reports.
/// Disabled while the Inline edit agent is Auto, as models belong to one provider.
pub(super) fn inline_edit_model_menu(
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> AnyElement {
    let current = ws.config.inline_edit_model.clone();
    let label = if current.is_empty() {
        String::from(tr!("settings.agent_picker.small_fast_model"))
    } else {
        current.clone()
    };
    let button = Button::new("settings-inline-edit-model")
        .xsmall()
        .outline()
        .label(format!("{label} ▾"));
    let Some(provider) = ProviderId::parse(&ws.config.inline_edit_agent) else {
        return button.disabled(true).into_any_element();
    };
    let default_label = tr!("settings.agent_picker.small_fast_model");
    model_menu(
        button,
        provider,
        current,
        default_label,
        cx,
        |ws, id, cx| {
            ws.config.inline_edit_model = id;
            ws.persist_config_async(cx);
            cx.notify();
        },
    )
}

/// Adds to `button` a menu with the default (an empty id, shown as `default_label`) and the models
/// the CLI of `provider` reports. A note says that the list is loading, or why
/// it is empty.
pub(super) fn model_menu(
    button: Button,
    provider: ProviderId,
    current: String,
    default_label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
    select: impl Fn(&mut CresoWorkspace, String, &mut Context<'_, CresoWorkspace>) + Copy + 'static,
) -> AnyElement {
    let workspace = cx.weak_entity();
    let fill = Rc::new(
        move |mut menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
            let known = ModelCatalog::menu(provider, &cx.chats_ref());
            let mut choices = vec![(String::new(), String::from(default_label))];
            choices.extend(known.choices.into_iter().map(|c| (c.id, c.label)));
            // Keep a saved model selectable even when the CLI did not report it.
            if !current.is_empty() && !choices.iter().any(|(id, _)| *id == current) {
                choices.push((current.clone(), current.clone()));
            }
            let only_default = choices.len() == 1;
            for (id, text) in choices {
                let checked = id == current;
                let workspace = workspace.clone();
                menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                    move |_, _, cx| {
                        let _ = workspace.update(cx, |ws, cx| select(ws, id.clone(), cx));
                    },
                ));
            }
            if known.loading || only_default {
                let note = if known.loading {
                    String::from(tr!("settings.shared.loading_models"))
                } else if let Some(err) = known.error {
                    tr!("settings.agent_picker.could_not_load_models", err)
                } else {
                    tr!(
                        "settings.agent_picker.reported_no_models",
                        provider = provider.display_name()
                    )
                };
                menu = menu.item(PopupMenuItem::new(note).disabled(true));
            }
            menu
        },
    );
    button
        .dropdown_menu(move |menu, window, cx| {
            live_catalog_menu(menu, Some(provider), window, cx, &fill)
        })
        .into_any_element()
}
