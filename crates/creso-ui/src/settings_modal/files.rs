use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::local_history::{
    self, ClearScope, LocalHistoryUsage, ROWS, SECTION_KEYWORDS, SECTION_TITLE,
};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use creso_core::{AutosaveTiming, FileDisplay};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable as _};
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

impl CresoWorkspace {
    pub(super) fn render_settings_files(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut actions = SettingsSection::new("File handling", query, &[]);
        actions.row("Autosave", &["save", "instant autosave"], |label| {
            let enabled = self.config.autosave;
            self.render_setting_row(
                label,
                "Save changes to existing files and extension documents automatically",
                Self::render_switch(
                    "settings-autosave",
                    label,
                    enabled,
                    cx,
                    |this, window, cx| {
                        this.toggle_autosave(window, cx);
                    },
                ),
                cx,
            )
        });
        actions.row("Autosave timing", &["autosave_timing", "delay", "after 1 s", "focus loss", "immediate"], |label| {
            let choice = |id, title, mode| Self::render_pill_choice(
                id, title, self.config.autosave_timing == mode, cx,
                move |ws, window, cx| ws.set_autosave_timing(mode, window, cx),
            );
            self.render_setting_row(
                label,
                "When autosave is on, save each edit, wait for a pause, or save when the editor loses focus",
                div().flex().gap_1()
                    .child(choice("autosave-immediate", "Immediate", AutosaveTiming::Immediate))
                    .child(choice("autosave-delay", "After 1 s", AutosaveTiming::AfterDelay))
                    .child(choice("autosave-focus", "On focus loss", AutosaveTiming::FocusLoss)),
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
                Self::render_switch(
                    "settings-confirm-delete",
                    label,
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

        let mut todo = SettingsSection::new("TODO Explorer", query, &["quick open", "comments"]);
        todo.row("Markers", &["todo", "fixme", "hack", "marker"], |label| {
            self.render_setting_row(
                label,
                "Words that ! in Quick Open finds in comments, Markdown, and text files (comma-separated, case-sensitive)",
                div()
                    .w(rems(11.0))
                    .child(Input::new(&settings.todo_markers_input)),
                cx,
            )
        });

        let history = self.render_local_history_section(query, cx);
        settings_page([
            actions.finish(muted),
            labels.finish(muted),
            todo.finish(muted),
            history,
        ])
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

/// Row label and search words at `index` of [`ROWS`].
fn row(index: usize) -> (&'static str, &'static [&'static str]) {
    ROWS.get(index).copied().unwrap_or(("", &[]))
}

impl CresoWorkspace {
    fn render_local_history_section(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let settings = self.config.local_history;
        let mut section = SettingsSection::new(SECTION_TITLE, query, SECTION_KEYWORDS);
        let (label, keywords) = row(0);
        section.row(label, keywords, |label| {
            self.render_setting_row(
                label,
                "Record every file change so you can restore earlier versions and undo the changes of an agent message",
                Self::render_switch(
                    "settings-local-history",
                    label,
                    settings.enabled,
                    cx,
                    move |this, _, cx| local_history::set_enabled(this, !settings.enabled, cx),
                ),
                cx,
            )
        });
        let (label, keywords) = row(1);
        section.row(label, keywords, |label| {
            self.render_setting_row(
                label,
                "Older versions are deleted",
                Self::render_stepper(
                    (
                        "settings-local-history-keep-dec",
                        "settings-local-history-keep-inc",
                    ),
                    settings.keep_label(),
                    cx,
                    local_history::step_keep,
                ),
                cx,
            )
        });
        let (label, keywords) = row(2);
        section.row(label, keywords, |label| {
            self.render_setting_row(
                label,
                "Beyond this size the oldest versions of the project are deleted",
                Self::render_stepper(
                    (
                        "settings-local-history-size-dec",
                        "settings-local-history-size-inc",
                    ),
                    settings.max_size_label(),
                    cx,
                    local_history::step_max_size,
                ),
                cx,
            )
        });
        let (label, keywords) = row(3);
        section.row(label, keywords, |label| {
            self.render_setting_row(
                label,
                self.local_history_usage().summary(),
                self.render_clear_buttons(cx),
                cx,
            )
        });
        section.finish(muted)
    }

    fn local_history_usage(&self) -> LocalHistoryUsage {
        match &self.modal.active {
            Some(ActiveModal::Settings(settings)) => {
                let settings: &SettingsModalState = settings;
                settings.local_history_usage
            }
            _ => LocalHistoryUsage::Unknown,
        }
    }

    fn render_clear_buttons(&self, cx: &Context<'_, Self>) -> Div {
        let has_project = self.explorer.root_path().is_some();
        div()
            .flex()
            .flex_row()
            .gap_1()
            .child(
                Button::new("settings-local-history-clear-project")
                    .small()
                    .label("Clear for this project")
                    .disabled(!has_project)
                    .on_click(cx.listener(|this, _, window, cx| {
                        local_history::clear(this, ClearScope::Project, window, cx);
                    })),
            )
            .child(
                Button::new("settings-local-history-clear-all")
                    .small()
                    .danger()
                    .label("Clear all")
                    .on_click(cx.listener(|this, _, window, cx| {
                        local_history::clear(this, ClearScope::All, window, cx);
                    })),
            )
    }

    /// `−` value `+` control; `step` receives whether to go up.
    fn render_stepper(
        ids: (&'static str, &'static str),
        value: String,
        cx: &Context<'_, Self>,
        step: fn(&mut Self, bool, &mut Context<'_, Self>),
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(Self::render_step_button(
                ids.0,
                "−",
                cx,
                move |this, _, cx| {
                    step(this, false, cx);
                },
            ))
            .child(
                div()
                    .w(rems(4.0))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .child(value),
            )
            .child(Self::render_step_button(
                ids.1,
                "+",
                cx,
                move |this, _, cx| {
                    step(this, true, cx);
                },
            ))
    }
}
