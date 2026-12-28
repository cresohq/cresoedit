//! The "Tell the new agent which files were already changed" switch in Settings → Agents.

use creso_kit::component::switch::Switch;
use creso_kit::{Context, Div};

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
    workspace.render_switch_row(
        label,
        tr!("settings.handoff_files.list_the_files_this_chat_changed"),
        Switch::new("settings-handoff-changed-files")
            .checked(workspace.config.handoff_changed_files)
            .tooltip(tr!("settings.handoff_files.when_a_chat_moves_to_a")),
        cx,
        |this, enabled, cx| {
            set_handoff_files_enabled(this, enabled, cx);
        },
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
    workspace.persist_switch(
        enabled,
        tr!("settings.handoff_files.changed_files_in_handoffs_on"),
        tr!("settings.handoff_files.changed_files_in_handoffs_off"),
        cx,
    );
}
