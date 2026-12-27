//! The "Tell the new agent which files were already changed" switch in Settings → Agents.

use gpui_kit::component::{Sizable, switch::Switch};
use gpui_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: creso_i18n::Key = tr_key!("settings.shared.tell_the_new_agent_which_files");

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
        .accessibility_label(String::from(LABEL.text()))
        .tooltip(tr!("settings.handoff_files.when_a_chat_moves_to_a"))
        .on_change(cx.listener(|this, enabled, _, cx| {
            set_handoff_files_enabled(this, *enabled, cx);
        }));
    workspace.render_setting_row(
        label,
        tr!("settings.handoff_files.list_the_files_this_chat_changed"),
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
        tr!("settings.handoff_files.changed_files_in_handoffs_on")
    } else {
        tr!("settings.handoff_files.changed_files_in_handoffs_off")
    });
    cx.notify();
}
