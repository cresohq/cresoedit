//! The composer's approval dropdown (Ask / Auto / Full Auto). For Claude Code chats it is the only
//! permission control: Claude's own mode dropdown is hidden, its mode follows the approval mode
//! (see [`creso_agents::claude_mode`]), and plan mode is a separate item in this menu.

use crate::Chat;
use creso_agents::claude_mode::{claude_mode_option, is_plan_active, offers_plan};
use creso_agents::{ApprovalMode, ProviderId};
use creso_chats_client::copy::ChatKey;
use creso_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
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
        let current =
            self.state
                .attached_cwd
                .as_deref()
                .map_or_else(ApprovalMode::default, |cwd| {
                    self.state
                        .chat_profiles(cx)
                        .approval_mode_for_workspace(cwd)
                });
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
        let (label, tooltip) = approval_button_text(current, plan.active);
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
