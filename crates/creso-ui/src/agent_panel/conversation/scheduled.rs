//! Planned-message strip above the composer.

use super::formatting::format_queue_preview;
use crate::agent_panel::schedule::format_send_at;
use crate::agent_panel::{AgentPanelView, AgentSessionRef};
use creso_agents::ScheduledPrompt;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{Context, Div, ParentElement, Styled, div, px};
use jiff::ZonedDateTime;

impl AgentPanelView {
    pub(super) fn render_scheduled_prompt_strip(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let local_id = session.state.local_id;
        let count = session.state.scheduled_prompts.len();
        let now = ZonedDateTime::now();

        let mut header_actions = div().flex().items_center().gap_1();
        if count > 1 {
            header_actions = header_actions.child(
                Button::new(("agent-scheduled-clear-btn", local_id))
                    .xsmall()
                    .ghost()
                    .label(tr!("agents.shared.clear"))
                    .tooltip(tr!("agents.scheduled.remove_all_planned_messages"))
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.clear_scheduled_prompts(local_id, cx);
                    })),
            );
        }

        let mut box_div = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1p5()
            .rounded_md()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(Icon::new(LucideIcon::Clock).xsmall().text_color(muted))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(muted)
                                    .child(tr!("agents.scheduled.scheduled", count)),
                            ),
                    )
                    .child(header_actions),
            );

        for item in session.state.scheduled_prompts.iter() {
            box_div = box_div.child(self.render_scheduled_prompt_row(session, item, &now, cx));
        }

        box_div
    }

    fn render_scheduled_prompt_row(
        &self,
        session: AgentSessionRef<'_>,
        item: &ScheduledPrompt,
        now: &ZonedDateTime,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let local_id = session.state.local_id;
        let id = item.id;
        let when = format_send_at(item.send_at, now);
        let header_attachment_count = item
            .attachments
            .iter()
            .filter(|att| att.inline_range.is_none())
            .count();
        let preview = format_queue_preview(&item.text, header_attachment_count);

        div()
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .bg(theme.background.opacity(0.65))
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(theme.foreground)
                    .child(tr!("agents.scheduled.send_at", when, preview)),
            )
            .child(
                Button::new(("agent-scheduled-send-now", id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::ArrowUp).xsmall())
                    .tooltip(tr!("agents.shared.send_now"))
                    .accessibility_label(tr!("agents.scheduled.send_planned_message_now"))
                    .disabled(session.state.rewinding)
                    .on_click(self.workspace_listener(move |this, _, window, cx| {
                        this.send_scheduled_prompt_now(local_id, id, window, cx);
                    })),
            )
            .child(
                Button::new(("agent-scheduled-remove-btn", id))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Trash).xsmall())
                    .tooltip(tr!("agents.scheduled.remove_planned_message"))
                    .accessibility_label(tr!("agents.scheduled.remove_planned_message"))
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.remove_scheduled_prompt(local_id, id, cx);
                    })),
            )
    }
}
