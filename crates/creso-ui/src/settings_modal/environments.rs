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
const PRECEDENCE: &str = "Inherited variables < active environment < a task's own [task.env]. \
Only new terminals, tasks and opted-in AI agents of this project use it; running processes keep \
their variables. Git and formatters never use it. Definitions are stored on this computer, not in the \
project; secret values are kept in an owner-only file.";

/// Settings → Environments page (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_settings_environments(
    ws: &CresoWorkspace,
    settings: &SettingsModalState,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let muted = cx.theme().muted_foreground;
    let mut section = SettingsSection::new("Environments", query, KEYWORDS);
    if crate::environments::active_root(ws).is_none() {
        section.row("Project environments", KEYWORDS, |label| {
            ws.render_setting_row(
                label,
                "Open a project folder to define environments for it",
                div(),
                cx,
            )
        });
        return settings_page([section.finish(muted)]);
    }
    match &settings.environments {
        Some(editor) if section.query().is_empty() && query.is_empty() => {
            section.child(div().text_xs().text_color(muted).child(PRECEDENCE));
            section.child(editor.clone());
        }
        _ => section.row("Manage environments", KEYWORDS, |label| {
            ws.render_setting_row(
                label,
                PRECEDENCE,
                Button::new("settings-environments-manage")
                    .small()
                    .primary()
                    .label("Manage…")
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
        }),
    }
    settings_page([section.finish(muted)])
}
