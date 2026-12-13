//! Settings → Workspace Profiles: named workspace setups shared by all projects.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{Context, Div, ParentElement, Styled, div};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;

const KEYWORDS: &[&str] = &[
    "profile",
    "workspace",
    "layout",
    "setup",
    "switch",
    "preset",
];

/// What a profile holds and what a switch keeps (shown on the page).
const ABOUT: &str = "A profile saves the panel layout, theme, editor font, shortcuts, terminal \
panel and agent choices. Profiles are shared by all projects; switching in a project window makes \
it that project's profile, restored whenever the project opens. Switching keeps open tabs, \
unsaved edits, terminals and agent chats. Changes you make afterwards stay out of the profile \
until you update it. Git identities, agent accounts and environment variables are never saved.";

/// Settings → Workspace Profiles page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_profiles(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let mut section = SettingsSection::new("Workspace Profiles", query, KEYWORDS);
    match &settings.profiles {
        Some(editor) if section.query().is_empty() && query.is_empty() => {
            section.child(div().text_xs().text_color(muted).child(ABOUT));
            section.child(editor.clone());
        }
        _ => section.row("Manage workspace profiles", KEYWORDS, |label| {
            ws.render_setting_row(
                label,
                ABOUT,
                Button::new("settings-profiles-manage")
                    .small()
                    .primary()
                    .label("Manage…")
                    .on_click(cx.listener(|ws, _, window, cx| {
                        crate::workspace_profiles::open_manage(ws, window, cx);
                    })),
                cx,
            )
        }),
    }
    settings_page([section.finish(muted)])
}
