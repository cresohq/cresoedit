//! The composer's approval dropdown (Ask / Auto / Full Auto). For Claude Code chats it is the only
//! permission control: Claude's own mode dropdown is hidden, its mode follows the approval mode
//! (see [`creso_agents::claude_mode`]), and plan mode is a separate item in this menu.

use super::dormant_options::option_button_label;
use crate::Chat;
use creso_agents::claude_mode::{claude_mode_option, is_plan_active, offers_plan};
use creso_agents::{ApprovalMode, ConfigOption, ProviderId};
use creso_chats_client::copy::ChatKey;
use creso_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
};
use creso_kit::{AnyElement, App, IntoElement};

use crate::ChatHandle;
use crate::{AgentPanelView, AgentSessionRef};

const PLAN_TOOLTIP: creso_i18n::Key =
    tr_key!("agents.approval_control.plan_claude_plans_before_it_changes");

/// Plan mode of a Claude chat, as its own mode reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlanState {
    offered: bool,
    active: bool,
}

/// Label and tooltip of the dropdown button: plan mode wins while it is on.
fn approval_button_text(current: ApprovalMode, plan_active: bool) -> (String, &'static str) {
    if plan_active {
        (
            String::from(tr!("agents.approval_control.plan")),
            PLAN_TOOLTIP.text(),
        )
    } else {
        (
            format!("{} ▾", creso_i18n::library_text(current.display_name())),
            creso_i18n::library_text(current.description()),
        )
    }
}

/// Fixed approval chip of an unattended chat (Creso Pilot, routines): it approves every action
/// whatever the workspace's approval mode is, so it offers no menu.
fn full_auto_chip(chat_key: ChatKey) -> Button {
    Button::new(("agent-approval-mode", chat_key.number()))
        .xsmall()
        .ghost()
        .label(creso_i18n::library_text(
            ApprovalMode::AutoApprove.display_name(),
        ))
        .tooltip(tr!(
            "agents.approval_control.this_chat_was_started_by_creso"
        ))
}

fn approval_item(
    label: &'static str,
    mode: ApprovalMode,
    current: ApprovalMode,
    plan_active: bool,
    (workspace, chat_key): (ChatHandle, ChatKey),
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .checked(current == mode)
        .on_click(move |_, _, cx| {
            let _ = workspace.update(cx, |this, cx| {
                this.choose_agent_approval_mode(chat_key, mode, plan_active, cx);
            });
        })
}

/// Keep workflow selectors like Build/Plan in `OpenCode` by the model. Claude
/// already has its own mapping and unattended chats have no approval menu.
pub(super) fn provider_mode(provider: ProviderId, full_auto: bool, opt: &ConfigOption) -> bool {
    !full_auto
        && provider != ProviderId::Claude
        && opt.id == "mode"
        && opt.choices.iter().any(|choice| choice.value == "default")
}

pub(super) fn option_items(
    mut menu: PopupMenu,
    workspace: &ChatHandle,
    chat_key: ChatKey,
    opt: &ConfigOption,
) -> PopupMenu {
    for choice in &opt.choices {
        let value = choice.value.clone();
        let id = opt.id.clone();
        let ws = workspace.clone();
        menu = menu.item(
            PopupMenuItem::new(choice.label.clone())
                .checked(choice.value == opt.current_value)
                .on_click(move |_, _, cx| {
                    let _ = ws.update(cx, |_, cx| {
                        Chat::set_agent_config_option(chat_key, id.clone(), value.clone(), cx);
                    });
                }),
        );
    }
    menu
}

impl AgentPanelView {
    pub(super) fn render_approval_control(
        &self,
        session: AgentSessionRef<'_>,
        cx: &App,
    ) -> AnyElement {
        let state = session.state;
        let chat_key = state.chat_key;
        if state.full_auto {
            return full_auto_chip(chat_key).into_any_element();
        }
        let project = self.state.attached_cwd.as_deref().unwrap_or(&state.cwd);
        let current = state.approval_mode(project, self.state.chat_profiles(cx));
        let plan = (state.provider == ProviderId::Claude)
            .then(|| claude_mode_option(&state.config_options))
            .flatten()
            .map_or(
                PlanState {
                    offered: false,
                    active: false,
                },
                |mode| PlanState {
                    offered: offers_plan(mode),
                    active: is_plan_active(mode),
                },
            );
        let mode = state
            .config_options
            .iter()
            .find(|opt| provider_mode(state.provider, state.full_auto, opt))
            .cloned();
        let provider = state.provider;
        let (mut label, mut tooltip) = approval_button_text(current, plan.active);
        if let Some(opt) = mode.as_ref().filter(|opt| opt.current_value != "default") {
            label = format!("{} · {label}", option_button_label(opt));
        }
        if state.approval.is_some() && !plan.active {
            tooltip = tr!("agents.approval_control.only_this_chat");
        }
        let workspace = self.workspace.clone();
        Button::new(("agent-approval-mode", chat_key.number()))
            .xsmall()
            .ghost()
            .label(label)
            .tooltip(tooltip)
            .dropdown_menu(move |menu, _, _| {
                let target = (workspace.clone(), chat_key);
                let menu = menu
                    .item(approval_item(
                        tr!("agents.approval_control.ask_confirm_every_action"),
                        ApprovalMode::Ask,
                        current,
                        plan.active,
                        target.clone(),
                    ))
                    .item(approval_item(
                        tr!("agents.approval_control.auto_auto_decide_safe_vs_risky"),
                        ApprovalMode::Auto,
                        current,
                        plan.active,
                        target.clone(),
                    ))
                    .item(approval_item(
                        tr!("agents.approval_control.full_auto_approve_everything"),
                        ApprovalMode::AutoApprove,
                        current,
                        plan.active,
                        target,
                    ));
                if let Some(opt) = &mode {
                    let title = format!("{} · {}", provider.display_name(), opt.label);
                    let menu = menu
                        .separator()
                        .item(PopupMenuItem::new(title).disabled(true));
                    return option_items(menu, &workspace, chat_key, opt);
                }
                if !plan.offered {
                    return menu;
                }
                let ws = workspace.clone();
                menu.separator().item(
                    PopupMenuItem::new(tr!(
                        "agents.approval_control.plan_plan_before_changing_files"
                    ))
                    .checked(plan.active)
                    .on_click(move |_, _, cx| {
                        let _ = ws.update(cx, |_, cx| {
                            Chat::set_claude_plan_mode(chat_key, !plan.active, cx);
                        });
                    }),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use creso_agents::{ConfigOption, ConfigOptionChoice, ProviderId};

    #[test]
    fn only_modes_with_a_default_move_into_an_available_approval_menu() {
        let mut opt = ConfigOption {
            id: "mode".into(),
            category: Some("mode".into()),
            label: "Mode".into(),
            current_value: "plan".into(),
            choices: ["build", "plan"]
                .map(|v| ConfigOptionChoice {
                    value: v.into(),
                    label: v.into(),
                })
                .to_vec(),
        };
        assert!(!super::provider_mode(ProviderId::OpenCode, false, &opt));
        opt.choices.push(ConfigOptionChoice {
            value: "default".into(),
            label: "Default".into(),
        });
        assert!(super::provider_mode(ProviderId::Antigravity, false, &opt));
        assert!(!super::provider_mode(ProviderId::Antigravity, true, &opt));
        assert!(!super::provider_mode(ProviderId::Claude, false, &opt));
        opt.id = "model".into();
        assert!(!super::provider_mode(ProviderId::Antigravity, false, &opt));
    }

    use super::{PLAN_TOOLTIP, approval_button_text};
    use creso_agents::ApprovalMode;

    #[test]
    fn button_names_plan_while_it_is_on() {
        assert_eq!(
            approval_button_text(ApprovalMode::AutoApprove, false),
            (
                String::from("Full Auto ▾"),
                creso_i18n::library_text(ApprovalMode::AutoApprove.description())
            )
        );
        assert_eq!(
            approval_button_text(ApprovalMode::Ask, true),
            (String::from("Plan ▾"), PLAN_TOOLTIP.text())
        );
    }
}
