//! Short labels for what a chat does and how long it takes.

use std::time::Duration;

use creso_ui_agents::agent_panel::state::Activity;

/// The label of `activity` in the interface language.
pub(crate) fn activity_label(activity: Activity<'_>) -> &str {
    match activity {
        Activity::Ready => tr!("agents.shared.ready"),
        Activity::Connecting => tr!("agents.shared.connecting"),
        Activity::Working => tr!("agents.shared.working"),
        Activity::Thinking => tr!("agents.general.thinking"),
        Activity::Writing => tr!("agents.general.writing_reply"),
        Activity::Tool(label) => label.unwrap_or_else(|| tr!("agents.general.running_a_tool")),
        Activity::WaitingForApproval => tr!("agents.general.waiting_for_approval"),
        Activity::WaitingForLimit => tr!("agents.general.waiting_for_usage_limit_reset"),
        Activity::Background => tr!("agents.general.running_in_background"),
        Activity::Error => tr!("agents.shared.error"),
    }
}

/// `14s` for a short time, `2:06` from a minute on.
pub(crate) fn format_elapsed(time: Duration) -> String {
    let secs = time.as_secs();
    if secs >= 60 {
        format!("{}:{:02}", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::format_elapsed;

    #[test]
    fn elapsed_time_switches_to_minutes_after_a_minute() {
        for (secs, label) in [(0, "0s"), (59, "59s"), (60, "1:00"), (126, "2:06")] {
            assert_eq!(format_elapsed(Duration::from_secs(secs)), label);
        }
    }
}
