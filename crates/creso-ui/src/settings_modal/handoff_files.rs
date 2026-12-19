//! The "Tell the new agent which files were already changed" switch in Settings → Agents.

use gpui_kit::component::{Sizable, switch::Switch};
use gpui_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: &str = "Tell the new agent which files were already changed";

/// Search keywords of the settings row.
pub(super) const KEYWORDS: &[&str] = &[
    "handoff",
    "switch provider",
    "switch account",
    "changed files",
    "local history",
    "resume",
];

/// The settings row with the switch.
pub(super) fn render_handoff_files_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let switch = Switch::new("settings-handoff-changed-files")
        .small()
        .checked(workspace.config.handoff_changed_files)
        .accessibility_label(String::from(LABEL))
        .tooltip(
            "When a chat moves to a new agent session (provider or account switch, or a resume \
             that failed), the first message also lists the files this chat already changed, \
             from Local History.",
        )
        .on_change(cx.listener(|this, enabled, _, cx| {
            set_handoff_files_enabled(this, *enabled, cx);
        }));
    workspace.render_setting_row(
        label,
        "List the files this chat changed when it continues in a new session (on by default)",
        switch,
        cx,
    )
}

fn set_handoff_files_enabled(
    workspace: &mut CresoWorkspace,
    enabled: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if workspace.config.handoff_changed_files == enabled {
        return;
    }
    workspace.config.handoff_changed_files = enabled;
    workspace.persist_config_async(cx);
    workspace.set_info(if enabled {
        "Changed files in handoffs: On"
    } else {
        "Changed files in handoffs: Off"
    });
    cx.notify();
}
