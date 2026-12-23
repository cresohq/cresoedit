//! The "Global instructions" row in Settings → Agents, which opens the global `AGENTS.md`.

use creso_core::paths::{create_file_if_missing, global_instructions_path};
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{Context, Div, Window};

use super::section::SettingsSection;
use crate::workspace::{CresoWorkspace, support_file};

/// The section with its one row, unless `query` filters it out.
pub(super) fn render_section(
    workspace: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new("Instructions", query, &["preferences"]);
    section.row(
        "Global instructions",
        &[
            "agents.md",
            "claude.md",
            "rules",
            "system prompt",
            "custom instructions",
        ],
        |label| {
            workspace.render_setting_row(
                label,
                "An AGENTS.md that every new agent chat gets, in all projects. Leave it empty to turn it off.",
                Button::new("settings-global-instructions")
                    .small()
                    .label("Open AGENTS.md")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_modal(window, cx);
                        open(this, window, cx);
                    })),
                cx,
            )
        },
    );
    section.finish(cx.theme().muted_foreground)
}

/// Opens the global `AGENTS.md` as the active tab, creating an empty one first when there is none
/// yet.
pub(crate) fn open(
    _: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let prepare = || {
        let path = global_instructions_path();
        create_file_if_missing(&path).map(|()| path)
    };
    let opened = "Opened the global AGENTS.md (applies to new agent chats)";
    support_file::open("the global AGENTS.md", opened, prepare, window, cx);
}
