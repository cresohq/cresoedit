//! Settings → Workspace Profiles: named workspace setups shared by all projects.

use super::manage_page::ManagePage;
use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div};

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
    let editor = settings.profiles.as_ref().filter(|_| query.is_empty());
    let page = ManagePage {
        about: ABOUT,
        manage: tr_key!("settings.profiles.manage_workspace_profiles"),
        id: "settings-profiles-manage",
        keywords: KEYWORDS,
        open: crate::workspace_profiles::open_manage,
    };
    page.fill(ws, &mut section, editor, cx);
    settings_page([section.finish(muted)])
}
