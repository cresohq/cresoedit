//! The "Import chats when adding a project" switch in Settings → Agents.

use creso_kit::component::switch::Switch;
use creso_kit::{Context, Div};

use crate::workspace::CresoWorkspace;

/// Label of the settings row.
pub(super) const LABEL: creso_i18n::Key =
    tr_key!("settings.shared.import_chats_when_adding_a_project");

/// Search keywords of the settings row.
pub(super) const KEYWORDS: &[&str] = &[
    "import",
    "claude",
    "codex",
    "antigravity",
    "chats",
    "project",
    "history",
    "archive",
];

/// The settings row with the switch.
pub(super) fn render_import_chats_setting_row(
    workspace: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    workspace.render_switch_row(
        label,
        tr!("settings.import_chats.search_and_import_earlier_chats_when"),
        Switch::new("settings-import-chats-on-add")
            .checked(workspace.config.import_chats_on_add)
            .tooltip(tr!("settings.import_chats.controls_automatic_import_only")),
        cx,
        |this, enabled, cx| {
            set_import_chats_enabled(this, enabled, cx);
        },
    )
}

fn set_import_chats_enabled(
    workspace: &mut CresoWorkspace,
    enabled: bool,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if workspace.config.import_chats_on_add == enabled {
        return;
    }
    workspace.config.import_chats_on_add = enabled;
    workspace.persist_switch(
        enabled,
        tr!("settings.import_chats.import_on_add_on"),
        tr!("settings.import_chats.import_on_add_off"),
        cx,
    );
}
