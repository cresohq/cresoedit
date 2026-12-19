use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{Context, Div};

pub(super) fn render_settings_git(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut git = SettingsSection::new("Git", query, &[]);
    git.row(
        "Git profiles",
        &["git identity", "user.name", "user.email", "commit author"],
        |label| {
            ws.render_setting_row(
                label,
                format!(
                    "Choose the commit identity for this repository. Current selection · {}",
                    ws.active_git_profile_label()
                ),
                Button::new("settings-git-profiles")
                    .small()
                    .label("Manage…")
                    .on_click(
                        cx.listener(|ws, _, window, cx| ws.open_git_profile_picker(window, cx)),
                    ),
                cx,
            )
        },
    );
    git.row(
        "Git inline blame",
        &["git", "blame", "author", "history", "commit"],
        |label| {
            let inline_blame = ws.config.git.inline_blame;
            ws.render_setting_row(
                label,
                "Show author, relative date, and commit summary at the end of the active line",
                CresoWorkspace::render_switch(
                    "settings-git-inline-blame",
                    label,
                    inline_blame,
                    cx,
                    CresoWorkspace::toggle_inline_blame,
                ),
                cx,
            )
        },
    );
    settings_page([
        git.finish(cx.theme().muted_foreground),
        ws.render_github_settings(query, cx),
    ])
}
