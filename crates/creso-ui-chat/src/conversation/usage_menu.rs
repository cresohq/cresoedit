//! The usage display at the top left of the composer: one limit, and all of them in a popover.

use creso_agents::{LocalSessionId, UsageSnapshot, UsageWindow};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    ActiveTheme, Icon, Sizable, Theme, ThemeStyled,
    button::{Button, ButtonVariants},
    popover::Popover,
};
use creso_kit::{
    Anchor, App, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Styled, div,
    px, relative,
};
use creso_ui_agents::editor::AppChats as _;

use crate::{AgentPanelView, AgentSessionRef};
use creso_ui_shared::actions::DismissModal;

/// Limits are yellow from here. Without a 5-hour limit, one may also take the first one's place.
const WARNING_PERCENT: f32 = 70.0;
const CRITICAL_PERCENT: f32 = 90.0;
/// The context window joins the limit in the composer from here.
const CONTEXT_NOTICE_PERCENT: f32 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UsageLevel {
    Normal,
    Warning,
    Critical,
}

impl UsageLevel {
    fn of(percent: f32) -> Self {
        if percent >= CRITICAL_PERCENT {
            Self::Critical
        } else if percent >= WARNING_PERCENT {
            Self::Warning
        } else {
            Self::Normal
        }
    }

    fn color(self, theme: &Theme) -> Hsla {
        match self {
            Self::Normal => theme.success,
            Self::Warning => theme.warning,
            Self::Critical => theme.danger,
        }
    }
}

/// The limit shown in the composer: always the 5-hour one when the provider has it. Otherwise the
/// provider's first, unless another limit is fuller and close to running out.
fn headline_window(windows: &[UsageWindow]) -> Option<&UsageWindow> {
    if let Some(five_hours) = windows.iter().find(|window| window.short_label() == "5h") {
        return Some(five_hours);
    }
    let first = windows.first()?;
    let fullest = windows
        .iter()
        .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))?;
    let takes_over =
        fullest.used_percent >= WARNING_PERCENT && fullest.used_percent > first.used_percent;
    Some(if takes_over { fullest } else { first })
}

/// Text of the composer's usage button, with a colored dot when it names a percentage.
fn usage_summary(usage: &UsageSnapshot) -> Option<(Option<UsageLevel>, String)> {
    let context = usage.context_fill_percent();
    if let Some(window) = headline_window(&usage.quota_windows) {
        let mut text = format!("{} {:.0}%", window.short_label(), window.used_percent);
        if let Some(percent) = context.filter(|percent| *percent >= CONTEXT_NOTICE_PERCENT) {
            text = tr!(
                "agents.usage_menu.ctx_2",
                text,
                percent = format_args!("{percent:.0}")
            );
        }
        return Some((Some(UsageLevel::of(window.used_percent)), text));
    }
    if let Some(percent) = context {
        return Some((
            Some(UsageLevel::of(percent)),
            tr!(
                "agents.usage_menu.ctx",
                percent = format_args!("{percent:.0}")
            ),
        ));
    }
    let tokens = usage.total_tokens();
    if tokens > 0 {
        return Some((
            None,
            tr!(
                "agents.usage_menu.token_count",
                count = UsageSnapshot::format_tokens(tokens)
            ),
        ));
    }
    usage.plan_label.clone().map(|plan| (None, plan))
}

/// One line of the popover, with a bar when it has a percentage.
#[derive(Debug, Clone, PartialEq)]
struct UsageRow {
    label: String,
    value: String,
    percent: Option<f32>,
}

fn usage_rows(usage: &UsageSnapshot, now_epoch_secs: u64) -> Vec<UsageRow> {
    let mut rows: Vec<UsageRow> = usage
        .quota_windows
        .iter()
        .map(|window| {
            let percent = window.used_percent;
            let value = match window.format_reset_countdown_from(now_epoch_secs) {
                Some(reset) if reset == "now" => tr!(
                    "agents.usage_menu.resets_now",
                    percent = format_args!("{percent:.0}")
                ),
                Some(reset) => tr!(
                    "agents.usage_menu.resets_in",
                    percent = format_args!("{percent:.0}"),
                    reset
                ),
                None => format!("{percent:.0}%"),
            };
            UsageRow {
                label: window.short_label().to_owned(),
                value,
                percent: Some(percent),
            }
        })
        .collect();
    if let Some(percent) = usage.context_fill_percent() {
        rows.push(UsageRow {
            label: String::from(tr!("agents.usage_menu.context")),
            value: format!("{percent:.0}%"),
            percent: Some(percent),
        });
    }
    let tokens = usage.total_tokens();
    if tokens > 0 {
        let total = UsageSnapshot::format_tokens(tokens);
        let value = if usage.input_tokens == 0 && usage.output_tokens == 0 {
            total
        } else {
            tr!(
                "agents.usage_menu.in_out",
                total,
                input_tokens = UsageSnapshot::format_tokens(usage.input_tokens),
                output_tokens = UsageSnapshot::format_tokens(usage.output_tokens)
            )
        };
        rows.push(UsageRow {
            label: String::from(tr!("agents.usage_menu.tokens")),
            value,
            percent: None,
        });
    }
    if let Some(plan) = &usage.plan_label {
        rows.push(UsageRow {
            label: String::from(tr!("agents.usage_menu.plan")),
            value: plan.clone(),
            percent: None,
        });
    }
    rows
}

impl AgentPanelView {
    /// The usage button with its popover, and the button that reads the limits again. `None` for
    /// a chat that has nothing to show and no limits to read.
    pub(super) fn render_usage_control(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let local_id = session.state.local_id;
        let summary = usage_summary(&session.state.usage);
        let refreshable = session.state.provider.supports_quota();
        if summary.is_none() && !refreshable {
            return None;
        }
        let refresh = refreshable.then(|| {
            let pressed = self.usage_refresh_pressed.clone();
            // Capture runs before the popover sees the press as one outside it.
            div()
                .debug_selector(|| String::from("agent-usage-refresh"))
                .capture_any_mouse_down(move |_, _, _| pressed.set(true))
                .child(
                    Button::new(("session-refresh-usage", local_id))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                        .tooltip(tr!("agents.usage_menu.refresh_usage_limits"))
                        .on_click(self.workspace_listener(move |_, _, _, cx| {
                            creso_ui_agents::agent_registry::AgentRegistry::refresh_usage(
                                local_id,
                                &cx.chats_ref(),
                            );
                            cx.notify();
                        })),
                )
        });
        Some(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .children(
                    summary.map(|(level, text)| self.usage_popover(local_id, level, text, cx)),
                )
                .children(refresh),
        )
    }

    fn usage_popover(
        &self,
        local_id: LocalSessionId,
        level: Option<UsageLevel>,
        text: String,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let dot = level.map(|level| {
            div()
                .flex_shrink_0()
                .size(px(5.0))
                .rounded_full()
                .bg(level.color(theme))
        });
        let button = Button::new(("agent-usage-button", local_id))
            .debug_selector(|| String::from("agent-usage-button"))
            .xsmall()
            .ghost()
            .tooltip(tr!("agents.usage_menu.show_usage_limits"))
            .children(dot)
            .child(div().text_color(theme.muted_foreground).child(text));
        let focus = self.usage_menu_focus.clone();
        let panel = cx.weak_entity();
        let refresh_pressed = self.usage_refresh_pressed.clone();
        let reset_pressed = refresh_pressed.clone();
        Popover::new(("agent-usage-popover", local_id))
            .anchor(Anchor::BottomLeft)
            .track_focus(&focus)
            // The surface below closes on presses outside it, except on the refresh button.
            .appearance(false)
            .overlay_closable(false)
            .on_open_change(move |_, _, _| reset_pressed.set(false))
            .trigger(button)
            // Built only while the popover is open.
            .content(move |_, _, cx| {
                let popover = cx.weak_entity();
                let outside = popover.clone();
                let refresh_pressed = refresh_pressed.clone();
                div()
                    .debug_selector(|| String::from("agent-usage-menu"))
                    .popover_style(cx)
                    .p_3()
                    .track_focus(&focus)
                    .on_mouse_down_out(move |_, window, cx| {
                        if !refresh_pressed.replace(false) {
                            let _ = outside.update(cx, |popover, cx| popover.dismiss(window, cx));
                        }
                    })
                    // The app binds `escape` to `DismissModal`, which wins over the popover's own.
                    .capture_action(move |_: &DismissModal, window, cx| {
                        cx.stop_propagation();
                        let _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                    })
                    .children(panel.upgrade().and_then(|panel| {
                        let session = panel.read(cx).runtime(cx)?.session(local_id)?;
                        Some(render_usage_rows(&session.usage, cx))
                    }))
            })
    }
}

fn render_usage_rows(usage: &UsageSnapshot, cx: &App) -> Div {
    let theme = cx.theme();
    let now = u64::try_from(jiff::Timestamp::now().as_second()).unwrap_or_default();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .min_w(px(240.0))
        .text_xs()
        .children(usage_rows(usage, now).into_iter().map(|row| {
            let bar = row.percent.map(|percent| {
                div()
                    .h(px(4.0))
                    .w_full()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(theme.border)
                    .child(
                        div()
                            .h_full()
                            .w(relative((percent / 100.0).clamp(0.0, 1.0)))
                            .rounded_full()
                            .bg(UsageLevel::of(percent).color(theme)),
                    )
            });
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .gap_4()
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_color(theme.foreground)
                                .child(row.label),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_color(theme.muted_foreground)
                                .child(row.value),
                        ),
                )
                .children(bar)
        }))
}

#[cfg(test)]
mod tests;
