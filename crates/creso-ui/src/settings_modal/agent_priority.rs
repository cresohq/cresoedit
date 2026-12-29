//! The "Run agents with lower priority" switch in Settings → Agents → Automation.

use creso_kit::component::switch::Switch;
use creso_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: creso_i18n::Key = tr_key!("settings.shared.run_agents_with_lower_priority");

/// Search keywords of the settings row.
pub(super) const KEYWORDS: &[&str] = &[
    "cpu",
    "processor",
    "nice",
    "slow",
    "responsive",
    "performance",
    "build",
];

/// The settings row with the switch.
pub(super) fn render_agent_priority_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    workspace.render_switch_row(
        label,
        tr!("settings.agent_priority.keeps_cresoedit_responsive"),
        Switch::new("settings-agent-lower-priority")
            .checked(workspace.config.agent_lower_priority)
            .tooltip(tr!(
                "settings.agent_priority.applies_to_agents_started_from_now"
            )),
        cx,
        |this, enabled, cx| {
            if this.config.agent_lower_priority == enabled {
                return;
            }
            this.config.agent_lower_priority = enabled;
            this.persist_switch(
                enabled,
                tr!("settings.agent_priority.lower_priority_on"),
                tr!("settings.agent_priority.lower_priority_off"),
                cx,
            );
        },
    )
}
