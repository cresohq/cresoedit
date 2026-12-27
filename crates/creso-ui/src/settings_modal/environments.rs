//! Settings → Environments: the current project's named environments.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{Context, Div, ParentElement, Styled, div};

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
    match &settings.environments {
        Some(editor) if section.query().is_empty() && query.is_empty() => {
            section.child(div().text_xs().text_color(muted).child(PRECEDENCE.text()));
            section.child(editor.clone());
        }
        _ => section.row(
            tr_key!("settings.environments.manage_environments"),
            KEYWORDS,
            |label| {
                ws.render_setting_row(
                    label,
                    PRECEDENCE.text(),
                    Button::new("settings-environments-manage")
                        .small()
                        .primary()
                        .label(tr!("settings.shared.manage"))
                        .on_click(cx.listener(|ws, _, window, cx| {
                            crate::environments::choose(
                                ws,
                                crate::environments::EnvironmentChoice::Manage,
                                window,
                                cx,
                            );
                        })),
                    cx,
                )
            },
        ),
    }
    settings_page([section.finish(muted)])
}
