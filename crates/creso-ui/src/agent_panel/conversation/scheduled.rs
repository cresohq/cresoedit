//! Planned-message strip above the composer.

use super::queue::{prompt_preview, prompt_row, prompt_strip};
use crate::agent_panel::schedule::format_send_at;
use crate::agent_panel::{AgentPanelView, AgentSessionRef};
use creso_agents::ScheduledPrompt;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{Context, Div, ParentElement, Styled, div, px};
use jiff::ZonedDateTime;

impl AgentPanelView {
    pub(super) fn render_scheduled_prompt_strip(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let local_id = session.state.local_id;
        let count = session.state.scheduled_prompts.len();
        let now = ZonedDateTime::now();

        let clear = (count > 1).then(|| {
            Button::new(("agent-scheduled-clear-btn", local_id))
                .xsmall()
                .ghost()
                .label(tr!("agents.shared.clear"))
                .tooltip(tr!("agents.scheduled.remove_all_planned_messages"))
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    this.clear_scheduled_prompts(local_id, cx);
                }))
        });
        let clock = Icon::new(LucideIcon::Clock)
            .xsmall()
            .text_color(cx.theme().muted_foreground);
        let title = tr!("agents.scheduled.scheduled", count);
        let mut box_div = prompt_strip(clock, title, clear, cx);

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
        let local_id = session.state.local_id;
        let id = item.id;
        let when = format_send_at(item.send_at, now);
        let preview = prompt_preview(&item.text, &item.attachments);

        prompt_row(cx)
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().foreground)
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
