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
const ABOUT: creso_i18n::Key = tr_key!("settings.profiles.a_profile_saves_the_panel_layout");

/// Settings → Workspace Profiles page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_profiles(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let mut section = SettingsSection::new(
        tr_key!("settings.shared.workspace_profiles"),
        query,
        KEYWORDS,
    );
    match &settings.profiles {
        Some(editor) if section.query().is_empty() && query.is_empty() => {
            section.child(div().text_xs().text_color(muted).child(ABOUT.text()));
            section.child(editor.clone());
        }
        _ => section.row(
            tr_key!("settings.profiles.manage_workspace_profiles"),
            KEYWORDS,
            |label| {
                ws.render_setting_row(
                    label,
                    ABOUT.text(),
                    Button::new("settings-profiles-manage")
                        .small()
                        .primary()
                        .label(tr!("settings.shared.manage"))
                        .on_click(cx.listener(|ws, _, window, cx| {
                            crate::workspace_profiles::open_manage(ws, window, cx);
                        })),
                    cx,
                )
            },
        ),
    }
    settings_page([section.finish(muted)])
}
