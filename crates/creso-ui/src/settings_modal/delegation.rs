//! Settings → Delegation. Configure runs, agents and reusable roles.

mod roles;
pub(crate) use roles::RoleEditor;

use std::rc::Rc;

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_core::agent_delegation::{DelegationTarget, MAX_PARALLEL_LIMIT, MAX_TARGETS};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, switch::Switch};
use gpui_kit::{AnyElement, Context, Div, IntoElement as _, ParentElement, Styled, div, px, rems};

use super::SettingsModalState;
use super::controls::ROW_TEXT_MIN_REMS;
use super::section::{SettingsSection, settings_page, settings_query_matches};
use crate::pilot::{ModelCatalog, live_catalog_menu};
use crate::workspace::CresoWorkspace;

const KEYWORDS: &[&str] = &[
    "delegate",
    "delegation",
    "subagent",
    "sub-agent",
    "other agents",
    "review",
    "fast",
    "harness",
];

/// Widest model button of an agent; a longer model id is cut off with an ellipsis.
const MODEL_BUTTON_MAX_REMS: f32 = 14.0;

pub(super) fn render_page(
    ws: &CresoWorkspace,
    modal: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let settings = &ws.config.agent_delegation;
    let mut general = SettingsSection::new(tr_key!("settings.shared.general"), query, KEYWORDS);
    general.row(
        tr_key!("settings.shared.let_chats_delegate_to_other_agents"),
        &[],
        |label| render_switch_row(ws, label, cx),
    );
    general.row(
        tr_key!("settings.shared.parallel_subagents"),
        &["parallel", "concurrency"],
        |label| render_parallel_row(ws, label, cx),
    );
    general.row(
        tr_key!("settings.shared.time_limit"),
        &["timeout", "minutes"],
        |label| render_timeout_row(ws, label, cx),
    );
    general.row(
        tr_key!("settings.shared.wake_the_chat_when_a_background"),
        &["notify"],
        |label| {
            let switch = Switch::new("settings-delegation-wake")
                .small()
                .checked(settings.wake_on_finish)
                .accessibility_label(String::from(label))
                .on_change(cx.listener(|this, enabled, _, cx| {
                    this.config.agent_delegation.wake_on_finish = *enabled;
                    this.persist_config_async(cx);
                    cx.notify();
                }));
            ws.render_setting_row(
                label,
                tr!("settings.delegation.start_a_new_turn_when_the"),
                switch,
                cx,
            )
        },
    );
    let mut agents = SettingsSection::new(tr_key!("settings.shared.agents"), query, KEYWORDS);
    if settings_query_matches(
        agents.query(),
        &[
            "allowed agents",
            "targets",
            "allowlist",
            "model",
            "profile",
            "roles",
        ],
    ) {
        agents.child(ws.render_setting_row(
            tr!("settings.delegation.allowed_agents"),
            tr!("settings.delegation.a_chat_picks_an_enabled_agent"),
            add_menu(ws, cx),
            cx,
        ));
        for (index, target) in settings.targets.iter().enumerate() {
            agents.child(render_target(ws, index, target, cx));
        }
    }
    settings_page([
        general.finish(muted),
        agents.finish(muted),
        roles::render_section(ws, modal, query, cx),
    ])
}

fn render_switch_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let switch = Switch::new("settings-delegation-enabled")
        .small()
        .checked(ws.config.agent_delegation.enabled)
        .accessibility_label(String::from(tr!(
            "settings.shared.let_chats_delegate_to_other_agents"
        )))
        .on_change(cx.listener(|this, enabled, _, cx| {
            this.config.agent_delegation.enabled = *enabled;
            this.persist_config_async(cx);
            this.set_info(if *enabled {
                tr!("settings.delegation.delegation_on_turn_it_on_per")
            } else {
                tr!("settings.delegation.delegation_off")
            });
            cx.notify();
        }));
    ws.render_setting_row(
        label,
        tr!("settings.delegation.a_chat_with_delegation_turned_on"),
        switch,
        cx,
    )
}

/// "Add agent" menu: one entry per profile of each enabled, installed provider.
fn add_menu(ws: &CresoWorkspace, cx: &Context<'_, CresoWorkspace>) -> AnyElement {
    let profiles = &ws.agent_state(cx).profiles;
    let mut choices: Vec<(ProviderId, String, String)> = Vec::new();
    for provider in ALL_PROVIDERS {
        if !profiles.is_provider_enabled(provider) || !ws.is_cli_installed(provider, cx) {
            continue;
        }
        for profile in profiles.profiles_for(provider) {
            choices.push((
                provider,
                profile.id.clone(),
                format!("{} · {}", provider.display_name(), profile.label),
            ));
        }
    }
    let full = ws.config.agent_delegation.targets.len() >= MAX_TARGETS;
    let button = Button::new("settings-delegation-add")
        .xsmall()
        .outline()
        .label(tr!("settings.delegation.add_agent"));
    if choices.is_empty() || full {
        return button.disabled(true).into_any_element();
    }
    let workspace = cx.weak_entity();
    button
        .dropdown_menu(move |mut menu, _, _| {
            for (provider, profile_id, text) in &choices {
                let workspace = workspace.clone();
                let target = DelegationTarget::new(provider.as_str(), Some(profile_id));
                menu = menu.item(PopupMenuItem::new(text.clone()).on_click(move |_, _, cx| {
                    let target = target.clone();
                    let _ = workspace.update(cx, |ws, cx| {
                        if ws.config.agent_delegation.add_target(target) {
                            ws.persist_config_async(cx);
                            cx.notify();
                        }
                    });
                }));
            }
            menu
        })
        .into_any_element()
}

fn render_target(
    ws: &CresoWorkspace,
    index: usize,
    target: &DelegationTarget,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let profiles = &ws.agent_state(cx).profiles;
    let provider = ProviderId::from_stored_key(&target.provider);
    let profile = target
        .profile
        .as_deref()
        .and_then(|id| profiles.profile_by_id(id));
    let name = match (provider, profile) {
        (Some(provider), Some(profile)) => {
            format!("{} · {}", provider.display_name(), profile.label)
        }
        (Some(provider), None) => provider.display_name().to_owned(),
        (None, _) => target.provider.clone(),
    };
    let problem = match provider {
        None => Some(tr!("settings.delegation.unknown_agent")),
        Some(provider) if !profiles.is_provider_enabled(provider) => Some(tr!(
            "settings.delegation.agent_turned_off_in_settings_providers"
        )),
        Some(_) if target.profile.is_some() && profile.is_none() => {
            Some(tr!("settings.delegation.profile_removed_this_agent_is_not"))
        }
        Some(_) => None,
    };
    let switch = Switch::new(("settings-delegation-agent", index))
        .small()
        .checked(target.enabled)
        .accessibility_label(tr!("settings.delegation.allow_delegation_to", name))
        .on_change(cx.listener(move |this, enabled, _, cx| {
            if let Some(target) = this.config.agent_delegation.targets.get_mut(index) {
                target.enabled = *enabled;
                this.persist_config_async(cx);
                cx.notify();
            }
        }));
    #[cfg(test)]
    let switch = {
        use gpui_kit::InteractiveElement as _;
        div()
            .debug_selector(move || format!("delegation-switch-{index}"))
            .child(switch)
    };
    let remove = Button::new(("settings-delegation-remove", index))
        .xsmall()
        .ghost()
        .label(tr!("common.remove"))
        .on_click(cx.listener(move |this, _, _, cx| {
            if index < this.config.agent_delegation.targets.len() {
                this.config.agent_delegation.targets.remove(index);
                this.persist_config_async(cx);
                cx.notify();
            }
        }));
    let title = div()
        .flex_1()
        .flex_basis(rems(ROW_TEXT_MIN_REMS))
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_0p5()
        .child(div().text_xs().truncate().child(name))
        .children(problem.map(|problem| div().text_xs().text_color(theme.danger).child(problem)))
        .children((problem.is_none() && target.roles.is_empty()).then(|| {
            div()
                .text_xs()
                .text_color(muted)
                .child(tr!("settings.delegation.no_role_assigned_pick_by_name"))
        }));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(theme.sidebar)
        .opacity(if target.enabled { 1.0 } else { 0.6 })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(switch)
                .child(title)
                .children(provider.map(|provider| model_menu(index, provider, target, cx)))
                .child(remove),
        )
        .child(roles::toggles(
            &ws.config.agent_delegation,
            index,
            target,
            cx,
        ))
}

/// The target's model: the provider's default or a model its CLI reports.
fn model_menu(
    index: usize,
    provider: ProviderId,
    target: &DelegationTarget,
    cx: &Context<'_, CresoWorkspace>,
) -> AnyElement {
    let current = target.model.clone().unwrap_or_default();
    let label = if current.is_empty() {
        String::from(tr!("settings.delegation.default_model"))
    } else {
        current.clone()
    };
    let workspace = cx.weak_entity();
    let fill = Rc::new(
        move |mut menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
            let known = ModelCatalog::menu(provider, cx);
            let mut choices: Vec<(String, String)> = vec![(
                String::new(),
                String::from(tr!("settings.delegation.default_model")),
            )];
            choices.extend(known.choices.into_iter().map(|c| (c.id, c.label)));
            if !current.is_empty() && !choices.iter().any(|(id, _)| *id == current) {
                choices.push((current.clone(), current.clone()));
            }
            if known.loading {
                menu = menu
                    .item(PopupMenuItem::new(tr!("settings.shared.loading_models")).disabled(true));
            }
            for (id, text) in choices {
                let checked = id == current;
                let workspace = workspace.clone();
                menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                    move |_, _, cx| {
                        let id = id.clone();
                        let _ = workspace.update(cx, |ws, cx| {
                            set_target_model(ws, index, id, cx);
                        });
                    },
                ));
            }
            menu
        },
    );
    Button::new(("settings-delegation-model", index))
        .xsmall()
        .outline()
        .max_w(rems(MODEL_BUTTON_MAX_REMS))
        .label(format!("{label} ▾"))
        .dropdown_menu(move |menu, window, cx| {
            live_catalog_menu(menu, Some(provider), window, cx, &fill)
        })
        .into_any_element()
}

fn set_target_model(
    ws: &mut CresoWorkspace,
    index: usize,
    model: String,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let settings = &mut ws.config.agent_delegation;
    let Some(mut changed) = settings.targets.get(index).cloned() else {
        return;
    };
    changed.model = (!model.is_empty()).then_some(model);
    // The same agent twice would be one target listed twice.
    if settings
        .targets
        .iter()
        .enumerate()
        .any(|(other, known)| other != index && known.same_agent(&changed))
    {
        ws.set_error(tr!("settings.delegation.this_agent_with_this_model_is"));
        cx.notify();
        return;
    }
    if let Some(target) = settings.targets.get_mut(index) {
        *target = changed;
    }
    ws.persist_config_async(cx);
    cx.notify();
}

fn render_parallel_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let value = ws.config.agent_delegation.max_parallel;
    let steps = stepper(
        (
            "settings-delegation-parallel-dec",
            "settings-delegation-parallel-inc",
        ),
        value.to_string(),
        cx,
        |ws, up| {
            let settings = &mut ws.config.agent_delegation;
            settings.max_parallel = if up {
                settings
                    .max_parallel
                    .saturating_add(1)
                    .min(MAX_PARALLEL_LIMIT)
            } else {
                settings.max_parallel.saturating_sub(1).max(1)
            };
        },
    );
    ws.render_setting_row(
        label,
        tr!("settings.delegation.delegated_subagents_that_may_run_at"),
        steps,
        cx,
    )
}

fn render_timeout_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let value = ws.config.agent_delegation.timeout_minutes;
    let steps = stepper(
        (
            "settings-delegation-timeout-dec",
            "settings-delegation-timeout-inc",
        ),
        tr!("settings.delegation.min", value),
        cx,
        |ws, up| {
            let settings = &mut ws.config.agent_delegation;
            settings.timeout_minutes = settings.step_timeout(up);
        },
    );
    ws.render_setting_row(
        label,
        tr!("settings.delegation.stop_a_subagent_if_its_task"),
        steps,
        cx,
    )
}

fn stepper(
    ids: (&'static str, &'static str),
    value: String,
    cx: &Context<'_, CresoWorkspace>,
    step: fn(&mut CresoWorkspace, bool),
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(CresoWorkspace::render_step_button(
            ids.0,
            "−",
            cx,
            move |ws, _, cx| {
                step(ws, false);
                ws.persist_config_async(cx);
                cx.notify();
            },
        ))
        .child(
            div()
                .w(rems(3.75))
                .flex()
                .justify_center()
                .text_xs()
                .child(value),
        )
        .child(CresoWorkspace::render_step_button(
            ids.1,
            "+",
            cx,
            move |ws, _, cx| {
                step(ws, true);
                ws.persist_config_async(cx);
                cx.notify();
            },
        ))
}
