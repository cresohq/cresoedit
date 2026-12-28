//! The "Global instructions" row in Settings → Agents, which opens the global `AGENTS.md`.

use creso_core::paths::{create_file_if_missing, global_instructions_path};
use creso_kit::component::{ActiveTheme, Sizable, button::Button};
use creso_kit::{Context, Div, Window};

use super::section::SettingsSection;
use crate::workspace::{CresoWorkspace, support_file};

/// The section with its one row, unless `query` filters it out.
pub(super) fn render_section(
    workspace: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new(
        tr_key!("settings.global_instructions.instructions"),
        query,
        &["preferences"],
    );
    section.row(
        tr_key!("settings.global_instructions.global_instructions"),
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
                tr!("settings.global_instructions.an_agents_md_that_every_new"),
                Button::new("settings-global-instructions")
                    .small()
                    .label(tr!("settings.global_instructions.open_agents_md"))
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
    let opened = tr!("settings.global_instructions.opened_the_global_agents_md_applies");
    support_file::open(
        tr!("settings.global_instructions.the_global_agents_md"),
        opened,
        prepare,
        window,
        cx,
    );
}
