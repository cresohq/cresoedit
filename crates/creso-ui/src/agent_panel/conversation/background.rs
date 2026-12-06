//! Strip above the composer with the agent's pending wake-up and running background tasks.
//!
//! Shows absolute times, so it needs no per-second re-render.

use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::{BackgroundTask, ScheduledWakeup};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{Context, Div, ParentElement, Styled, div, px};
use jiff::tz::TimeZone;

use crate::agent_panel::{AgentPanelView, AgentSessionRef};
use crate::agent_registry::AgentRegistry;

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
        let theme = cx.theme();
        let mut strip = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1p5()
            .rounded_md()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(theme.border);
        if let Some(wakeup) = wakeup {
            strip = strip.child(background_row(
                LucideIcon::Clock,
                wakeup_label(wakeup, &TimeZone::system()),
                None,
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
                .tooltip("Stop background task")
                .accessibility_label("Stop background task")
                .on_click(self.workspace_listener(move |this, _, _, cx| {
                    let cwd = this.bound_agent_cwd(cx);
                    AgentRegistry::stop_background_task(&cwd, local_id, task_id.clone(), cx);
                }))
        });
        background_row(LucideIcon::Terminal, task_label(task), stop, cx)
    }
}

/// One icon + label row with an optional action button.
fn background_row(
    icon: LucideIcon,
    label: String,
    action: Option<Button>,
    cx: &Context<'_, AgentPanelView>,
) -> Div {
    let theme = cx.theme();
    let row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_xs()
                .text_color(theme.foreground)
                .child(label),
        );
    match action {
        Some(button) => row.child(button),
        None => row,
    }
}

/// `Wakes up at 21:36 · check CI` in the local time zone.
pub(super) fn wakeup_label(wakeup: &ScheduledWakeup, tz: &TimeZone) -> String {
    let time = wakeup
        .at
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .and_then(|secs| jiff::Timestamp::from_second(secs).ok())
        .map(|ts| ts.to_zoned_datetime(tz.clone()))
        .map_or_else(
            || String::from("soon"),
            |when| format!("at {:02}:{:02}", when.hour(), when.minute()),
        );
    let reason = wakeup.reason.trim();
    if reason.is_empty() {
        format!("Wakes up {time}")
    } else {
        format!("Wakes up {time} · {reason}")
    }
}

/// `Shell · sleep 60`: the task type, then what runs.
pub(super) fn task_label(task: &BackgroundTask) -> String {
    let kind = match task.kind.as_str() {
        "shell" => "Shell",
        "monitor" => "Monitor",
        "workflow" => "Workflow",
        "agent" | "subagent" => "Subagent",
        _ => "Background task",
    };
    let name = [task.name.trim(), task.description.trim()]
        .into_iter()
        .find(|text| !text.is_empty());
    match name {
        Some(name) if name != kind => format!("{kind} · {name}"),
        _ => kind.to_owned(),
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
