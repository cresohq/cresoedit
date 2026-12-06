use super::section::{SettingsSection, settings_page};
use crate::workspace::CresoWorkspace;
use creso_core::FileDisplay;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_files(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut actions = SettingsSection::new("File handling", query, &[]);
        actions.row("Autosave", &["save", "instant autosave"], |label| {
            let enabled = self.config.autosave;
            self.render_setting_row(
                label,
                "Save changes to existing files immediately",
                Self::render_pill_choice(
                    "settings-autosave",
                    if enabled { "On" } else { "Off" },
                    enabled,
                    cx,
                    |this, _, cx| this.toggle_autosave(cx),
                ),
                cx,
            )
        });
        actions.row("Confirm file deletion", &["delete", "explorer"], |label| {
            let confirm = self.config.confirm_delete;
            self.render_setting_row(
                label,
                crate::actions::shortcut_text(
                    "Ask before deleting files in the Explorer ({key:secondary-z} can undo)",
                ),
                Self::render_pill_choice(
                    "settings-confirm-delete",
                    if confirm { "On" } else { "Off" },
                    confirm,
                    cx,
                    |this, _, cx| this.toggle_confirm_delete(cx),
                ),
                cx,
            )
        });

        let mut labels = SettingsSection::new("File lists", query, &[]);
        labels.row(
            "File labels in Git and Search",
            &[
                "file list labels",
                "relative path",
                "file name",
                "filename",
                "basename",
                "changes",
                "project search",
            ],
            |label| self.render_file_display_row(label, cx),
        );

        settings_page([actions.finish(muted), labels.finish(muted)])
    }

    fn render_file_display_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let mode = self.config.file_display;
        self.render_setting_row(
            label,
            "Show the full relative path or only the file name in Git and Project Search",
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(Self::render_pill_choice(
                    "settings-file-display-path",
                    "Relative path",
                    mode == FileDisplay::Path,
                    cx,
                    |this, _, cx| this.set_file_display(FileDisplay::Path, cx),
                ))
                .child(Self::render_pill_choice(
                    "settings-file-display-name",
                    "File name",
                    mode == FileDisplay::Name,
                    cx,
                    |this, _, cx| this.set_file_display(FileDisplay::Name, cx),
                )),
            cx,
        )
    }
}
