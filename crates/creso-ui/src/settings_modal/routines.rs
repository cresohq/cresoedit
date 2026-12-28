//! The Routines switch in Settings → Agents.

use creso_kit::component::switch::Switch;
use creso_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// The settings row with the Routines switch.
pub(super) fn render_routines_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    workspace.render_switch_row(
        label,
        tr!("settings.routines.run_saved_prompts_on_a_schedule"),
        Switch::new("settings-routines")
            .checked(workspace.config.routines_enabled)
            .tooltip(tr!("settings.routines.save_prompts_an_agent_runs_on")),
        cx,
        |this, enabled, cx| {
            set_routines_enabled(this, enabled, cx);
        },
    )
}

fn set_routines_enabled(
    workspace: &mut CresoWorkspace,
    enabled: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if workspace.config.routines_enabled == enabled {
        return;
    }
    workspace.config.routines_enabled = enabled;
    // Applies it to the whole app and every open window.
    workspace.persist_switch(
        enabled,
        tr!("settings.routines.routines_on"),
        tr!("settings.routines.routines_off"),
        cx,
    );
}
