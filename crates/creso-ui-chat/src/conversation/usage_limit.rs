//! Waiting banner shown when a chat hit a usage limit with a known reset time.
//!
//! Displays an absolute send time (like `Today 17:00`), so it needs no per-second redraws.

use creso_agents::PendingUsageLimitContinue;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{Context, Div, FontWeight, ParentElement, Styled, div, px};
use creso_ui_agents::editor::AppChats as _;
use creso_ui_agents::words::ChatError;
use jiff::ZonedDateTime;

use crate::schedule::format_send_at;
use crate::{AgentPanelView, AgentSessionRef};
use creso_ui_agents::agent_registry::AgentRegistry;

impl AgentPanelView {
    /// Renders the calm waiting strip shown instead of a dead error while waiting for a quota
    /// reset to send `continue`.
    pub(super) fn render_usage_limit_continue_banner(
        &self,
        session: AgentSessionRef<'_>,
        pending: &PendingUsageLimitContinue,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let accent = theme.warning;
        let local_id = session.state.local_id;
        let now = ZonedDateTime::now();
        let when = format_send_at(pending.send_at, &now);

        let mut banner = div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w(px(0.0))
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(accent.opacity(0.12))
            .border_1()
            .border_color(accent.opacity(0.55))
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
                            .child(Icon::new(LucideIcon::Clock).xsmall().text_color(accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .truncate()
                                    .child(tr!("agents.usage_limit.usage_limit_reached")),
                            ),
                    )
                    .child(
                        Button::new(("agent-usage-limit-cancel-btn", local_id))
                            .xsmall()
                            .ghost()
                            .label(tr!("common.cancel"))
                            .tooltip(tr!(
                                "agents.usage_limit.cancel_automatic_continue_after_reset"
                            ))
                            .accessibility_label(tr!(
                                "agents.usage_limit.cancel_automatic_continue_after_reset"
                            ))
                            .on_click(self.workspace_listener(move |this, _, _, cx| {
                                let cwd = this.bound_agent_cwd(cx);
                                AgentRegistry::cancel_usage_limit_continue(
                                    &cwd,
                                    local_id,
                                    &mut cx.chats(),
                                );
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.foreground)
                    .child(tr!("agents.usage_limit.will_send_continue_after", when)),
            );

        if let Some(error_msg) = session
            .state
            .last_error
            .as_ref()
            .map(ChatError::text)
            .as_deref()
            .map(str::trim)
            .filter(|msg| !msg.is_empty())
        {
            banner = banner.child(
                div()
                    .min_w(px(0.0))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(error_msg.to_owned()),
            );
        }

        banner
    }
}

/// Short meta-strip status shown while waiting for a usage limit reset, e.g.
/// `Waiting · continues Today 17:00`.
pub(super) fn usage_limit_status_label(
    pending: &PendingUsageLimitContinue,
    now: &ZonedDateTime,
) -> String {
    let when = format_send_at(pending.send_at, now);
    tr!("agents.usage_limit.waiting_continues", when)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::time::{Duration, UNIX_EPOCH};

    use creso_agents::{PendingUsageLimitContinue, ResetTimeSource};
    use jiff::civil::Date;
    use jiff::tz::TimeZone;

    use super::usage_limit_status_label;

    #[test]
    fn formats_meta_strip_status_with_waiting_time() -> Result<(), Box<dyn Error>> {
        let now = Date::new(2026, 12, 11)?
            .at(11, 0, 0, 0)
            .to_zoned_datetime(TimeZone::system())?;
        let later = now.checked_add(jiff::ToSpan::hours(2))?;
        let secs = u64::try_from(later.timestamp().as_second())?;
        let pending = PendingUsageLimitContinue {
            send_at: UNIX_EPOCH + Duration::from_secs(secs),
            source: ResetTimeSource::MessageText,
        };
        let label = usage_limit_status_label(&pending, &now);
        assert!(label.starts_with("Waiting · continues Today "));
        Ok(())
    }
}
