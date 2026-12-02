use super::formatting::{plan_step_count, truncate_plan_overview};
use crate::agent_panel::{AgentPanelView, surface::AgentPanelEvent};
use creso_agents::{AgentPlan, PlanDecision};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder as _, px,
};

impl AgentPanelView {
    pub(super) fn render_pending_plan_bar(
        &self,
        local_id: u64,
        plan: &AgentPlan,
        cx: &Context<'_, Self>,
    ) -> Div {
        self.render_plan_card(local_id, plan, true, cx)
    }

    /// Compact plan strip: title, short overview, Open / Accept / Reject — full body lives in the editor.
    pub(super) fn render_plan_card(
        &self,
        local_id: u64,
        plan: &AgentPlan,
        show_actions: bool,
        cx: &Context<'_, Self>,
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
            .map_or_else(|| String::from("Plan"), ToOwned::to_owned);
        let status_label = match plan.decision {
            PlanDecision::Pending => "Awaiting approval",
            PlanDecision::Accepted => "Accepted",
            PlanDecision::Rejected => "Rejected",
            PlanDecision::Cancelled => "Cancelled",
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
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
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
                    todo.status.display_name(),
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
                    .child(format!("{step_count} steps — open to review")),
            );
        }

        card = card.child(self.render_plan_actions(
            local_id,
            plan.request_id.as_str(),
            interactive,
            cx,
        ));
        card
    }

    fn render_plan_actions(
        &self,
        local_id: u64,
        request_id: &str,
        interactive: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let open_id = request_id.to_owned();
        let open_elem_id = plan_action_element_id(local_id, request_id);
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
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(AgentPanelEvent::OpenPlanDocument {
                            session: local_id,
                            request_id: open_id.clone(),
                        });
                    }))
                    .child("Open Preview"),
            );

        if interactive {
            row = row
                .child(
                    div()
                        .id(("plan-accept", local_id))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(theme.primary)
                        .text_xs()
                        .text_color(theme.primary_foreground)
                        .cursor_pointer()
                        .on_click(self.workspace_listener(move |this, _, _, cx| {
                            this.respond_agent_plan(local_id, true, cx);
                        }))
                        .child("Accept"),
                )
                .child(
                    div()
                        .id(("plan-reject", local_id))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(theme.danger)
                        .text_xs()
                        .text_color(theme.primary_foreground)
                        .cursor_pointer()
                        .on_click(self.workspace_listener(move |this, _, _, cx| {
                            this.respond_agent_plan(local_id, false, cx);
                        }))
                        .child("Reject"),
                );
        }

        row
    }
}

fn plan_action_element_id(local_id: u64, request_id: &str) -> u64 {
    let mut hash = local_id ^ 0xC0FF_EE42;
    for byte in request_id.as_bytes() {
        hash = hash.wrapping_mul(131).wrapping_add(u64::from(*byte));
    }
    hash
}
