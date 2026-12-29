use super::formatting::{plan_step_count, truncate_plan_overview};
use crate::AgentPanelView;
use crate::event_ui::Asking;
use creso_agents::{AgentPlan, PlanDecision};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    App, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder as _, px,
};

impl AgentPanelView {
    pub(crate) fn render_pending_plan_bar(&self, chat: &Asking, plan: &AgentPlan, cx: &App) -> Div {
        self.render_plan_card(chat, plan, true, cx)
    }

    /// Compact plan strip: title, short overview, Open / Accept / Reject — full body lives in the editor.
    pub(super) fn render_plan_card(
        &self,
        chat: &Asking,
        plan: &AgentPlan,
        show_actions: bool,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let interactive = show_actions && plan.decision == PlanDecision::Pending;
        let title = plan
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map_or_else(
                || String::from(tr!("agents.shared.plan")),
                ToOwned::to_owned,
            );
        let status_label = match plan.decision {
            PlanDecision::Pending => tr!("agents.plans.awaiting_approval"),
            PlanDecision::Accepted => tr!("agents.plans.accepted"),
            PlanDecision::Rejected => tr!("agents.plans.rejected"),
            PlanDecision::Cancelled => tr!("agents.plans.cancelled"),
            PlanDecision::Informational => "",
        };
        let status_color = match plan.decision {
            PlanDecision::Pending => theme.warning,
            PlanDecision::Accepted => theme.success,
            PlanDecision::Rejected | PlanDecision::Cancelled => theme.danger,
            PlanDecision::Informational => muted,
        };
        let overview = plan
            .overview
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(truncate_plan_overview);
        let step_count = plan_step_count(plan);

        let mut card = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(theme.primary.opacity(0.08))
            .border_1()
            .border_color(theme.primary.opacity(0.35))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .min_w(px(0.0))
                            .child(
                                Icon::new(LucideIcon::ListTodo)
                                    .xsmall()
                                    .text_color(theme.primary),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(title),
                            ),
                    )
                    .when(!status_label.is_empty(), |row| {
                        row.child(div().text_xs().text_color(status_color).child(status_label))
                    }),
            );

        if plan.decision == PlanDecision::Informational {
            return card.children(plan.todos.iter().map(|todo| {
                div().text_xs().text_color(muted).child(format!(
                    "{} · {}",
                    creso_i18n::library_text(todo.status.display_name()),
                    todo.content
                ))
            }));
        }

        if let Some(overview) = overview {
            card = card.child(div().text_xs().text_color(muted).child(overview));
        } else if step_count > 0 {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("agents.plans.steps_open_to_review", step_count)),
            );
        }

        card =
            card.child(self.render_plan_actions(chat, plan.request_id.as_str(), interactive, cx));
        card
    }

    fn render_plan_actions(
        &self,
        chat: &Asking,
        request_id: &str,
        interactive: bool,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        let open_id = request_id.to_owned();
        let accept_id = open_id.clone();
        let (open_chat, accept_chat, reject_chat) = (chat.clone(), chat.clone(), chat.clone());
        let reject_id = open_id.clone();
        let open_elem_id = plan_action_element_id(chat.number(), request_id);
        let mut row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1p5()
            .pt_0p5()
            .child(
                div()
                    .id(("plan-open", open_elem_id))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(theme.secondary)
                    .text_xs()
                    .text_color(theme.foreground)
                    .cursor_pointer()
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.open_agent_plan_preview(&open_chat, &open_id, window, cx);
                    }))
                    .child(tr!("agents.plans.open_preview")),
            );

        if interactive {
            row = row
                .child(
                    div()
                        .id(("plan-accept", chat.number()))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(theme.primary)
                        .text_xs()
                        .text_color(theme.primary_foreground)
                        .cursor_pointer()
                        .on_click(self.workspace_listener(move |this, _, _, cx| {
                            this.respond_agent_plan(&accept_chat, &accept_id, true, cx);
                        }))
                        .child(tr!("agents.plans.accept")),
                )
                .child(
                    div()
                        .id(("plan-reject", chat.number()))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(theme.danger)
                        .text_xs()
                        .text_color(theme.primary_foreground)
                        .cursor_pointer()
                        .on_click(self.workspace_listener(move |this, _, _, cx| {
                            this.respond_agent_plan(&reject_chat, &reject_id, false, cx);
                        }))
                        .child(tr!("agents.shared.reject")),
                );
        }

        row
    }
}

fn plan_action_element_id(chat: u64, request_id: &str) -> u64 {
    let mut hash = chat ^ 0xC0FF_EE42;
    for byte in request_id.as_bytes() {
        hash = hash.wrapping_mul(131).wrapping_add(u64::from(*byte));
    }
    hash
}
