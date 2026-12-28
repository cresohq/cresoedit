//! Settings → Environments: the current project's named environments.

use super::manage_page::ManagePage;
use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div, div};

use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;

const KEYWORDS: &[&str] = &[
    "environment",
    "variables",
    "env",
    ".env",
    "staging",
    "production",
    "secrets",
];

/// How the active environment combines with other variables (shown on the page).
const PRECEDENCE: creso_i18n::Key =
    tr_key!("settings.environments.inherited_variables_active_environment");

/// Settings → Environments page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_environments(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let mut section =
        SettingsSection::new(tr_key!("settings.shared.environments"), query, KEYWORDS);
    if crate::environments::active_root(ws).is_none() {
        section.row(
            tr_key!("settings.environments.project_environments"),
            KEYWORDS,
            |label| {
                ws.render_setting_row(
                    label,
                    tr!("settings.environments.open_a_project_folder_to_define"),
                    div(),
                    cx,
                )
            },
        );
        return settings_page([section.finish(muted)]);
    }
    let editor = settings.environments.as_ref().filter(|_| query.is_empty());
    let page = ManagePage {
        about: PRECEDENCE,
        manage: tr_key!("settings.environments.manage_environments"),
        id: "settings-environments-manage",
        keywords: KEYWORDS,
        open: |ws, window, cx| {
            crate::environments::choose(
                ws,
                crate::environments::EnvironmentChoice::Manage,
                window,
                cx,
            );
        },
    };
    page.fill(ws, &mut section, editor, cx);
    settings_page([section.finish(muted)])
}
