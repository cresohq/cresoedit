use super::{SettingsModalState, settings_query_matches};
use crate::workspace::CresoWorkspace;
use creso_core::{ImageToolbarPosition, LogLevel};
use gpui_kit::component::{ActiveTheme, input::Input};
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

impl CresoWorkspace {
    pub(super) fn render_settings_editor_section(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let show_tab_size =
            settings_query_matches(query, &["editor", "tab size", "indent", "spaces", "tab"]);
        let show_wrap = settings_query_matches(
            query,
            &["editor", "soft wrap", "wrap", "lines", "word wrap"],
        );
        let show_exts = settings_query_matches(
            query,
            &[
                "editor",
                "always wrap",
                "extensions",
                "soft wrap",
                "md",
                "txt",
            ],
        );
        let show_autosave =
            settings_query_matches(query, &["editor", "autosave", "save", "instant"]);
        let show_image_toolbar = settings_query_matches(
            query,
            &["editor", "image", "toolbar", "preview", "svg", "position"],
        );
        let show_log_level = settings_query_matches(
            query,
            &[
                "editor",
                "log",
                "logging",
                "log level",
                "debug",
                "trace",
                "diagnostics",
            ],
        );

        let mut section = div().flex().flex_col().gap_2();
        if query.is_empty() {
            section = section.child(div().text_xs().text_color(muted).child("EDITOR"));
        }
        if show_tab_size {
            section = section.child(self.render_editor_tab_size_row(cx));
        }
        if show_wrap {
            let soft_wrap = self.config.soft_wrap;
            section = section.child(self.render_setting_row(
                "Soft wrap",
                "Wrap long lines to fit the editor (⌥Z)",
                Self::render_pill_choice(
                    "settings-soft-wrap",
                    if soft_wrap { "On" } else { "Off" },
                    soft_wrap,
                    cx,
                    Self::toggle_soft_wrap,
                ),
                cx,
            ));
        }
        if show_exts {
            section = section.child(
                self.render_setting_row(
                    "Always wrap extensions",
                    "Keep soft wrap enabled for these extensions even when off (comma-separated)",
                    div()
                        .w(rems(11.0))
                        .child(Input::new(&settings.wrap_extensions_input)),
                    cx,
                ),
            );
        }
        if show_autosave {
            let autosave = self.config.autosave;
            section = section.child(self.render_setting_row(
                "Instant autosave",
                "Save changes to existing files immediately",
                Self::render_pill_choice(
                    "settings-autosave",
                    if autosave { "On" } else { "Off" },
                    autosave,
                    cx,
                    |this, _, cx| this.toggle_autosave(cx),
                ),
                cx,
            ));
        }
        if show_image_toolbar {
            section = section.child(self.render_image_toolbar_position_row(cx));
        }
        if show_log_level {
            section = section.child(self.render_log_level_row(cx));
        }
        section.child(self.render_settings_tab_bar_rows(query, cx))
    }

    fn render_log_level_row(&self, cx: &Context<'_, Self>) -> Div {
        let current = self.config.log_level;
        let choices = [
            (LogLevel::Error, "settings-log-level-error", "Error"),
            (LogLevel::Warn, "settings-log-level-warn", "Warn"),
            (LogLevel::Info, "settings-log-level-info", "Info"),
            (LogLevel::Debug, "settings-log-level-debug", "Debug"),
            (LogLevel::Trace, "settings-log-level-trace", "Trace"),
        ]
        .into_iter()
        .fold(
            div().flex().flex_row().gap_1(),
            |row, (level, id, label)| {
                row.child(Self::render_pill_choice(
                    id,
                    label,
                    current == level,
                    cx,
                    move |this, _, cx| {
                        this.set_log_level(level, cx);
                    },
                ))
            },
        );
        self.render_setting_row(
            "Log level",
            "File + stderr verbosity (CRESO_LOG / RUST_LOG override; applies on restart)",
            choices,
            cx,
        )
    }

    fn render_image_toolbar_position_row(&self, cx: &Context<'_, Self>) -> Div {
        let pos = self.config.image_toolbar_position;
        self.render_setting_row(
            "Image toolbar",
            "Place the image / SVG preview bar above or below the content",
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(Self::render_pill_choice(
                    "settings-image-toolbar-top",
                    "Top",
                    pos == ImageToolbarPosition::Top,
                    cx,
                    |this, _, cx| {
                        this.set_image_toolbar_position(ImageToolbarPosition::Top, cx);
                    },
                ))
                .child(Self::render_pill_choice(
                    "settings-image-toolbar-bottom",
                    "Bottom",
                    pos == ImageToolbarPosition::Bottom,
                    cx,
                    |this, _, cx| {
                        this.set_image_toolbar_position(ImageToolbarPosition::Bottom, cx);
                    },
                )),
            cx,
        )
    }

    fn render_editor_tab_size_row(&self, cx: &Context<'_, Self>) -> Div {
        let tab_size = self.config.tab_size;
        self.render_setting_row(
            "Tab size",
            "Spaces per indentation level",
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(Self::render_pill_choice(
                    "settings-tab-2",
                    "2",
                    tab_size == 2,
                    cx,
                    |this, _, cx| this.set_tab_size(2, cx),
                ))
                .child(Self::render_pill_choice(
                    "settings-tab-4",
                    "4",
                    tab_size == 4,
                    cx,
                    |this, _, cx| this.set_tab_size(4, cx),
                ))
                .child(Self::render_pill_choice(
                    "settings-tab-8",
                    "8",
                    tab_size == 8,
                    cx,
                    |this, _, cx| this.set_tab_size(8, cx),
                )),
            cx,
        )
    }

    fn render_settings_tab_bar_rows(&self, query: &str, cx: &Context<'_, Self>) -> Div {
        let show_icons = settings_query_matches(
            query,
            &["editor", "tab icons", "tabs", "icons", "file icons"],
        );
        let show_close = settings_query_matches(
            query,
            &["editor", "tab close", "close button", "tabs", "close"],
        );
        let show_new =
            settings_query_matches(query, &["editor", "new tab", "tab bar", "plus", "tabs"]);
        let show_preview = settings_query_matches(
            query,
            &[
                "editor",
                "preview",
                "preview tabs",
                "tabs",
                "temporary",
                "ephemeral",
                "reuse",
            ],
        );

        let mut section = div().flex().flex_col().gap_2();
        if show_icons {
            section = section.child(self.render_setting_row(
                "Tab icons",
                "Show file icons on open editor tabs",
                Self::render_pill_choice(
                    "settings-tab-icons",
                    if self.config.show_tab_icons {
                        "On"
                    } else {
                        "Off"
                    },
                    self.config.show_tab_icons,
                    cx,
                    |this, _, cx| this.toggle_tab_icons(cx),
                ),
                cx,
            ));
        }
        if show_close {
            section = section.child(self.render_setting_row(
                "Tab close button",
                "Show × close button on open editor tabs",
                Self::render_pill_choice(
                    "settings-tab-close-btn",
                    if self.config.show_tab_close_button {
                        "On"
                    } else {
                        "Off"
                    },
                    self.config.show_tab_close_button,
                    cx,
                    |this, _, cx| this.toggle_tab_close_button(cx),
                ),
                cx,
            ));
        }
        if show_new {
            section = section.child(self.render_setting_row(
                "New tab button",
                "Show + button in the editor tab bar",
                Self::render_pill_choice(
                    "settings-tab-bar-plus",
                    if self.config.show_tab_bar_new_button {
                        "On"
                    } else {
                        "Off"
                    },
                    self.config.show_tab_bar_new_button,
                    cx,
                    |this, _, cx| this.toggle_tab_bar_new_button(cx),
                ),
                cx,
            ));
        }
        if show_preview {
            section = section.child(self.render_setting_row(
                "Preview tabs",
                "Browsing a file reuses one italic preview tab until you edit it; off keeps every file open",
                Self::render_pill_choice(
                    "settings-preview-tabs",
                    if self.config.preview_tabs {
                        "On"
                    } else {
                        "Off"
                    },
                    self.config.preview_tabs,
                    cx,
                    |this, _, cx| this.toggle_preview_tabs(cx),
                ),
                cx,
            ));
        }
        section
    }
}
