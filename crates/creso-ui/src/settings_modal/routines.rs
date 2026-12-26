//! The Routines switch in Settings → Agents.

use gpui_kit::component::{Sizable, switch::Switch};
use gpui_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// The settings row with the Routines switch.
pub(super) fn render_routines_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let switch = Switch::new("settings-routines")
        .small()
        .checked(workspace.config.routines_enabled)
        .accessibility_label(String::from(tr!("settings.shared.routines")))
        .tooltip(tr!("settings.routines.save_prompts_an_agent_runs_on"))
        .on_change(cx.listener(|this, enabled, _, cx| {
            set_routines_enabled(this, *enabled, cx);
        }));
    workspace.render_setting_row(
        label,
        tr!("settings.routines.run_saved_prompts_on_a_schedule"),
        switch,
        cx,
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
    workspace.persist_config_async(cx);
    workspace.set_info(if enabled {
        tr!("settings.routines.routines_on")
    } else {
        tr!("settings.routines.routines_off")
    });
    cx.notify();
}
