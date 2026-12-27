//! Strip above the composer with the agent's pending wake-up and running background tasks.
//!
//! Shows absolute times, so it needs no per-second re-render.

use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::{BackgroundTask, BackgroundWork, ScheduledWakeup};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{Context, Div, FontWeight, Hsla, ParentElement, Styled, div, px};
use jiff::tz::TimeZone;

use crate::agent_panel::session_tab::one_line_capped;
use crate::agent_panel::{AgentPanelView, AgentSessionRef};
use crate::agent_registry::AgentRegistry;
use crate::terminal_panel::FollowedTask;

impl AgentPanelView {
    /// Renders the strip, or `None` when the agent has no pending work.
    pub(super) fn render_background_work_strip(
        &self,
        session: AgentSessionRef<'_>,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let work = &session.state.background;
        let wakeup = work.wakeup(SystemTime::now());
        if wakeup.is_none() && work.tasks().is_empty() {
            return None;
        }
        let accent = background_accent(cx);
        let count = work.tasks().len();
        let header = if count == 0 {
            String::from(tr!("agents.background.waiting_for_wake_up"))
        } else {
            tr!("agents.background.running_in_background", count)
        };
        let mut strip = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1p5()
            .rounded_md()
            .bg(accent.opacity(0.1))
            .border_1()
            .border_color(accent.opacity(0.7))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Icon::new(if count == 0 {
                            LucideIcon::Clock
                        } else {
                            LucideIcon::Terminal
                        })
                        .xsmall()
                        .text_color(accent),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(accent)
                            .child(header),
                    ),
            );
        if let Some(wakeup) = wakeup {
            let local_id = session.state.local_id;
            let cancel = Button::new("agent-wakeup-cancel")
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Square).xsmall())
                .tooltip(tr!("agents.background.cancel_wake_up"))
                .accessibility_label(tr!("agents.background.cancel_wake_up"))
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    let cwd = this.bound_agent_cwd(cx);
                    AgentRegistry::cancel_wakeup(&cwd, local_id, cx);
                }));
            strip = strip.child(background_row(
                LucideIcon::Clock,
                &wakeup_label(wakeup, &TimeZone::system()),
                Some(cancel),
                cx,
            ));
        }
        for task in work.tasks() {
            strip = strip.child(self.render_background_task_row(session, task, cx));
        }
        Some(strip)
    }

    fn render_background_task_row(
        &self,
        session: AgentSessionRef<'_>,
        task: &BackgroundTask,
        cx: &Context<'_, Self>,
    ) -> Div {
        let stop = task.can_stop.then(|| {
            let local_id = session.state.local_id;
            let task_id = task.id.clone();
            Button::new(("agent-background-stop", stable_id(&task.id)))
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Square).xsmall())
                .tooltip(tr!("agents.background.stop_background_task"))
                .accessibility_label(tr!("agents.background.stop_background_task"))
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    let cwd = this.bound_agent_cwd(cx);
                    AgentRegistry::stop_background_task(&cwd, local_id, task_id.clone(), cx);
                }))
        });
        let open = FollowedTask::from_task(session.state.local_id, task).map(|followed| {
            Button::new(("agent-background-open", stable_id(&task.id)))
                .xsmall()
                .ghost()
                .icon(Icon::new(IconName::SquareTerminal).xsmall())
                .tooltip(tr!("agents.background.open_in_terminal"))
                .accessibility_label(tr!("agents.background.open_in_terminal"))
                .on_click(self.workspace_listener(move |this, _, window, cx| {
                    let ended = AgentRegistry::follow_background_task(
                        followed.key.local_id,
                        &followed.key.task_id,
                        cx,
                    );
                    this.open_background_output(followed.clone(), ended, window, cx);
                }))
        });
        background_row(
            LucideIcon::Terminal,
            &task.label(),
            open.into_iter().chain(stop),
            cx,
        )
    }
}

/// Longest text of a row in the strips above the composer; the row cuts it at its width.
pub(super) const MAX_ROW_CHARS: usize = 400;

/// One icon + label row with optional action buttons. The label can be a whole shell script.
fn background_row(
    icon: LucideIcon,
    label: &str,
    actions: impl IntoIterator<Item = Button>,
    cx: &Context<'_, AgentPanelView>,
) -> Div {
    let theme = cx.theme();
    let row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .child(Icon::new(icon).xsmall().text_color(background_accent(cx)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_xs()
                .text_color(theme.foreground)
                .child(one_line_capped(label, MAX_ROW_CHARS)),
        );
    row.children(actions)
}

/// Accent color of background work, distinct from Ready (muted) and Working (primary).
pub(in crate::agent_panel) fn background_accent(cx: &gpui_kit::App) -> Hsla {
    cx.theme().info
}

/// Status that replaces "Ready" while the agent still has work in the background:
/// `Background · 2 tasks · wakes 21:36` or `Waiting · wakes 21:36`.
pub(in crate::agent_panel) fn background_status_label(
    work: &BackgroundWork,
    now: SystemTime,
    tz: &TimeZone,
) -> Option<String> {
    let wakes = work.wakeup(now).map(|wakeup| {
        clock_time(wakeup.at, tz).map_or_else(
            || String::from(tr!("agents.background.wakes_soon")),
            |time| tr!("agents.background.wakes", time),
        )
    });
    match (work.tasks().len(), wakes) {
        (0, None) => None,
        (0, Some(wakes)) => Some(tr!("agents.background.waiting", wakes)),
        (count, wakes) => {
            let tasks = tr_n!("agents.background.tasks", count);
            Some(wakes.map_or_else(
                || tr!("agents.background.background_2", tasks),
                |wakes| tr!("agents.background.background", tasks, wakes),
            ))
        }
    }
}

/// `21:36` in `tz`.
fn clock_time(at: SystemTime, tz: &TimeZone) -> Option<String> {
    let secs = i64::try_from(at.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let when = jiff::Timestamp::from_second(secs)
        .ok()?
        .to_zoned_datetime(tz.clone());
    Some(format!("{:02}:{:02}", when.hour(), when.minute()))
}

/// `Wakes up at 21:36 · check CI` in the local time zone.
pub(super) fn wakeup_label(wakeup: &ScheduledWakeup, tz: &TimeZone) -> String {
    let time = clock_time(wakeup.at, tz).map_or_else(
        || String::from(tr!("agents.background.soon")),
        |t| tr!("agents.background.at", t),
    );
    let reason = wakeup.reason.trim();
    if reason.is_empty() {
        tr!("agents.background.wakes_up_2", time)
    } else {
        tr!("agents.background.wakes_up", time, reason)
    }
}

/// Element ID for a task row, stable across frames.
fn stable_id(task_id: &str) -> u64 {
    task_id
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

#[cfg(test)]
mod tests;
