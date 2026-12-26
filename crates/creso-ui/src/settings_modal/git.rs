use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{Context, Div};

pub(super) fn render_settings_git(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut git = SettingsSection::new(tr_key!("settings.git.git"), query, &[]);
    git.row(
        tr_key!("settings.git.git_profiles"),
        &["git identity", "user.name", "user.email", "commit author"],
        |label| {
            ws.render_setting_row(
                label,
                tr!(
                    "settings.git.choose_the_commit_identity_for_this",
                    active_git_profile_label = ws.active_git_profile_label()
                ),
                Button::new("settings-git-profiles")
                    .small()
                    .label(tr!("settings.shared.manage"))
                    .on_click(
                        cx.listener(|ws, _, window, cx| ws.open_git_profile_picker(window, cx)),
                    ),
                cx,
            )
        },
    );
    git.row(
        tr_key!("settings.shared.git_inline_blame"),
        &["git", "blame", "author", "history", "commit"],
        |label| {
            let inline_blame = ws.config.git.inline_blame;
            ws.render_setting_row(
                label,
                tr!("settings.git.show_author_relative_date_and_commit"),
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
