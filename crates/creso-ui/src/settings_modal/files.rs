use super::SettingsModalState;
use super::controls::{button_group, setting_field};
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
        let mut actions = SettingsSection::new(tr_key!("settings.files.file_handling"), query, &[]);
        actions.row(
            tr_key!("settings.shared.autosave"),
            &["save", "instant autosave"],
            |label| {
                let enabled = self.config.autosave;
                self.render_setting_row(
                    label,
                    tr!("settings.files.save_changes_to_existing_files_and"),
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
            },
        );
        actions.row(
            tr_key!("settings.shared.autosave_timing"),
            &[
                "autosave_timing",
                "delay",
                "after 1 s",
                "focus loss",
                "immediate",
            ],
            |label| self.render_autosave_timing_row(label, cx),
        );
        actions.row(
            tr_key!("settings.shared.confirm_file_deletion"),
            &["delete", "explorer"],
            |label| {
                let confirm = self.config.confirm_delete;
                self.render_setting_row(
                    label,
                    crate::actions::shortcut_text(tr_template!(
                        "settings.files.ask_before_deleting_files_in_the"
                    )),
                    Self::render_switch(
                        "settings-confirm-delete",
                        label,
                        confirm,
                        cx,
                        |this, _, cx| this.toggle_confirm_delete(cx),
                    ),
                    cx,
                )
            },
        );

        let mut labels = SettingsSection::new(tr_key!("settings.files.file_lists"), query, &[]);
        labels.row(
            tr_key!("settings.shared.file_labels_in_git_and_search"),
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

        let mut todo = SettingsSection::new(
            tr_key!("settings.files.todo_explorer"),
            query,
            &["quick open", "comments"],
        );
        todo.row(
            tr_key!("settings.files.markers"),
            &["todo", "fixme", "hack", "marker"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.files.words_that_in_quick_open_finds"),
                    setting_field(11.0, Input::new(&settings.todo_markers_input)),
                    cx,
                )
            },
        );

        let history = self.render_local_history_section(query, cx);
        settings_page([
            actions.finish(muted),
            labels.finish(muted),
            todo.finish(muted),
            history,
        ])
    }

    fn render_autosave_timing_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let choice = |id, title, mode| {
            Self::render_pill_choice(
                id,
                title,
                self.config.autosave_timing == mode,
                cx,
                move |ws, window, cx| ws.set_autosave_timing(mode, window, cx),
            )
        };
        self.render_setting_row(
            label,
            tr!("settings.files.when_autosave_is_on_save_each"),
            button_group()
                .child(choice(
                    "autosave-immediate",
                    tr!("settings.files.immediate"),
                    AutosaveTiming::Immediate,
                ))
                .child(choice(
                    "autosave-delay",
                    tr!("settings.files.after_1_s"),
                    AutosaveTiming::AfterDelay,
                ))
                .child(choice(
                    "autosave-focus",
                    tr!("settings.files.on_focus_loss"),
                    AutosaveTiming::FocusLoss,
                )),
            cx,
        )
    }

    fn render_file_display_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let mode = self.config.file_display;
        self.render_setting_row(
            label,
            tr!("settings.files.show_the_full_relative_path_or"),
            button_group()
                .child(Self::render_pill_choice(
                    "settings-file-display-path",
                    tr!("settings.files.relative_path"),
                    mode == FileDisplay::Path,
                    cx,
                    |this, _, cx| this.set_file_display(FileDisplay::Path, cx),
                ))
                .child(Self::render_pill_choice(
                    "settings-file-display-name",
                    tr!("settings.files.file_name"),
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
    ROWS.get(index)
        .map_or(("", &[]), |(label, keywords)| (label.text(), *keywords))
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
                tr!("settings.files.record_every_file_change_so_you"),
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
                tr!("settings.files.older_versions_are_deleted"),
                Self::render_stepper(
                    (
                        "settings-local-history-keep-dec",
                        "settings-local-history-keep-inc",
                    ),
                    tr_n!("settings.files.days", settings.keep_days),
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
                tr!("settings.files.beyond_this_size_the_oldest_versions"),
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
        button_group()
            .child(
                Button::new("settings-local-history-clear-project")
                    .small()
                    .label(tr!("settings.files.clear_for_this_project"))
                    .disabled(!has_project)
                    .on_click(cx.listener(|this, _, window, cx| {
                        local_history::clear(this, ClearScope::Project, window, cx);
                    })),
            )
            .child(
                Button::new("settings-local-history-clear-all")
                    .small()
                    .danger()
                    .label(tr!("settings.files.clear_all"))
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
