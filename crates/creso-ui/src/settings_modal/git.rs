use super::git_category_matches;
use crate::workspace::CresoWorkspace;
use creso_core::GitFileDisplay;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_git_section(&self, query: &str, cx: &Context<'_, Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let show_file_display = git_category_matches(query);

        let mut section = div().flex().flex_col().gap_2();
        if query.is_empty() {
            section = section.child(div().text_xs().text_color(muted).child("GIT"));
        }
        if show_file_display {
            section = section.child(self.render_git_file_display_row(cx));
        }
        section
    }

    fn render_git_file_display_row(&self, cx: &Context<'_, Self>) -> Div {
        let mode = self.config.git_file_display;
        self.render_setting_row(
            "Changes list labels",
            "Show the full relative path or only the file name in the Git panel",
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(Self::render_pill_choice(
                    "settings-git-file-display-path",
                    "Path",
                    mode == GitFileDisplay::Path,
                    cx,
                    |this, _, cx| this.set_git_file_display(GitFileDisplay::Path, cx),
                ))
                .child(Self::render_pill_choice(
                    "settings-git-file-display-name",
                    "Name",
                    mode == GitFileDisplay::Name,
                    cx,
                    |this, _, cx| this.set_git_file_display(GitFileDisplay::Name, cx),
                )),
            cx,
        )
    }
}
