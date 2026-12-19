//! Settings → Agents → Delegation: whether chats may hand subtasks to other agents, which agents
//! (provider, profile, model, role tags), how many may run at once, and for how long.

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_core::agent_delegation::{
    DelegationTarget, MAX_PARALLEL_LIMIT, MAX_TARGETS, SUGGESTED_ROLES,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, switch::Switch};
use gpui_kit::{AnyElement, Context, Div, IntoElement as _, ParentElement, Styled, div, px, rems};

use super::section::SettingsSection;
use crate::pilot::ModelCatalog;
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

pub(super) fn render_section(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new("Delegation", query, KEYWORDS);
    section.row("Let chats delegate to other agents", &[], |label| {
        render_switch_row(ws, label, cx)
    });
    let settings = &ws.config.agent_delegation;
    if settings.enabled {
        section.row("Allowed agents", &["targets", "allowlist"], |label| {
            ws.render_setting_row(
                label,
                "Only these agents can be started; a chat picks one by name or role tag",
                add_menu(ws, cx),
                cx,
            )
        });
        for (index, target) in settings.targets.iter().enumerate() {
            section.child(render_target(ws, index, target, cx));
        }
        section.row(
            "Parallel subagents",
            &["parallel", "concurrency"],
            |label| render_parallel_row(ws, label, cx),
        );
        section.row("Time limit", &["timeout", "minutes"], |label| {
            render_timeout_row(ws, label, cx)
        });
    }
    section.finish(cx.theme().muted_foreground)
}

fn render_switch_row(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let switch = Switch::new("settings-delegation-enabled")
        .small()
        .checked(ws.config.agent_delegation.enabled)
        .accessibility_label(String::from("Let chats delegate to other agents"))
        .on_change(cx.listener(|this, enabled, _, cx| {
            this.config.agent_delegation.enabled = *enabled;
            this.persist_config_async(cx);
            this.set_info(if *enabled {
                "Delegation: On (turn it on per chat in the chat header)"
            } else {
                "Delegation: Off"
            });
            cx.notify();
        }));
    ws.render_setting_row(
        label,
        "A chat with delegation turned on can hand focused subtasks to the agents below; they show as subagents in the chat (off by default)",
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
        .label("Add agent ▾");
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
        None => Some("Unknown agent"),
        Some(provider) if !profiles.is_provider_enabled(provider) => {
            Some("Agent turned off in Settings → Providers")
        }
        Some(_) if target.profile.is_some() && profile.is_none() => {
            Some("Profile removed; this agent is not used")
        }
        Some(_) => None,
    };
    let mut roles = div().flex().items_center().gap_1();
    for role in SUGGESTED_ROLES {
        let set = target.roles.iter().any(|known| known == role);
        let button = Button::new(("settings-delegation-role", index * 16 + role.len()))
            .xsmall()
            .label(*role)
            .tooltip(format!("Agents can pick this target by the role “{role}”"))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(target) = this.config.agent_delegation.targets.get_mut(index) {
                    target.toggle_role(role);
                    this.persist_config_async(cx);
                    cx.notify();
                }
            }));
        roles = roles.child(if set {
            button.primary()
        } else {
            button.ghost()
        });
    }
    let remove = Button::new(("settings-delegation-remove", index))
        .xsmall()
        .ghost()
        .label("Remove")
        .on_click(cx.listener(move |this, _, _, cx| {
            if index < this.config.agent_delegation.targets.len() {
                this.config.agent_delegation.targets.remove(index);
                this.persist_config_async(cx);
                cx.notify();
            }
        }));
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(theme.sidebar)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_xs().truncate().child(name))
                .children(
                    problem.map(|problem| div().text_xs().text_color(theme.danger).child(problem)),
                )
                .children((problem.is_none() && target.roles.is_empty()).then(|| {
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("No role: picked by name, or when it is the first agent")
                })),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .children(provider.map(|provider| model_menu(index, provider, target, cx)))
                .child(roles)
                .child(remove),
        )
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
        String::from("Default model")
    } else {
        current.clone()
    };
    let workspace = cx.weak_entity();
    Button::new(("settings-delegation-model", index))
        .xsmall()
        .outline()
        .label(format!("{label} ▾"))
        .dropdown_menu(move |mut menu, _, cx| {
            ModelCatalog::ensure(provider, cx);
            let known = ModelCatalog::menu(provider, cx);
            let mut choices: Vec<(String, String)> =
                vec![(String::new(), String::from("Default model"))];
            choices.extend(known.choices.into_iter().map(|c| (c.id, c.label)));
            if !current.is_empty() && !choices.iter().any(|(id, _)| *id == current) {
                choices.push((current.clone(), current.clone()));
            }
            if known.loading {
                menu = menu.item(PopupMenuItem::new("Loading models…").disabled(true));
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
        ws.set_error("This agent with this model is already allowed.");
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
        "Delegated subagents that may run at the same time across all chats",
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
        format!("{value} min"),
        cx,
        |ws, up| {
            let settings = &mut ws.config.agent_delegation;
            settings.timeout_minutes = settings.step_timeout(up);
        },
    );
    ws.render_setting_row(
        label,
        "A delegated subagent that runs longer is stopped (applies to new chat connections)",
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
