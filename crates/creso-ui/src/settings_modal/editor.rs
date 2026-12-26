use super::SettingsModalState;
use super::controls::{button_group, setting_field};
use super::section::{SettingsSection, settings_page};
use crate::actions::shortcut_text;
use crate::workspace::CresoWorkspace;
use crate::workspace::formatting::reset_formatter_prompts;
use creso_core::ImageToolbarPosition;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable as _, input::Input};
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

const EDITORCONFIG_KEYWORDS: &[&str] = &[
    "editorconfig",
    ".editorconfig",
    "indentation",
    "line endings",
    "trailing whitespace",
    "final newline",
];

impl CresoWorkspace {
    pub(super) fn render_settings_editor_section(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut text = SettingsSection::new(tr!("settings.editor.text"), query, &[]);
        self.add_font_settings(&mut text, cx);
        self.add_editor_behavior_rows(&mut text, settings, cx);
        self.add_editor_feature_rows(&mut text, settings, cx);

        let mut previews = SettingsSection::new(
            tr!("settings.editor.previews"),
            query,
            &["image", "svg", "video"],
        );
        previews.row(
            tr!("settings.shared.preview_toolbar_position"),
            &["top", "bottom", "toolbar"],
            |label| self.render_image_toolbar_position_row(label, cx),
        );
        previews.row(
            tr!("settings.shared.autoplay_videos"),
            &["video", "mp4", "play"],
            |label| {
                let enabled = self.config.autoplay_videos;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.start_playing_a_video_as_soon"),
                    Self::render_switch(
                        "settings-autoplay-videos",
                        label,
                        enabled,
                        cx,
                        |this, _, cx| this.toggle_autoplay_videos(cx),
                    ),
                    cx,
                )
            },
        );

        let mut extensions = SettingsSection::new(
            tr!("settings.editor.extension_editors"),
            query,
            &["extensions"],
        );
        extensions.row(
            tr!("settings.shared.recover_unsaved_edits"),
            &["crash", "recovery", "hex", "tables", "image"],
            |label| {
                let enabled = self.config.extension_editor_recovery;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.keep_edits_in_memory_if_a"),
                    Self::render_switch(
                        "settings-extension-editor-recovery",
                        label,
                        enabled,
                        cx,
                        |this, _, cx| this.toggle_extension_editor_recovery(cx),
                    ),
                    cx,
                )
            },
        );
        settings_page([
            text.finish(muted),
            self.render_settings_tab_bar_rows(query, cx),
            previews.finish(muted),
            extensions.finish(muted),
            self.render_settings_languages(query, cx),
        ])
    }

    fn add_editor_behavior_rows(
        &self,
        text: &mut SettingsSection<'_>,
        settings: &SettingsModalState,
        cx: &Context<'_, Self>,
    ) {
        self.add_indentation_rows(text, cx);
        text.row(
            tr!("settings.shared.editorconfig"),
            EDITORCONFIG_KEYWORDS,
            |label| {
                let enabled = self.config.editorconfig;
                self.render_setting_row(
                    label,
                    shortcut_text(tr_template!("settings.editor.editorconfig_hint")),
                    Self::render_switch(
                        "settings-editorconfig",
                        label,
                        enabled,
                        cx,
                        Self::toggle_editorconfig,
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.soft_wrap"),
            &["word wrap", "line wrapping"],
            |label| {
                let soft_wrap = self.config.soft_wrap;
                self.render_setting_row(
                    label,
                    shortcut_text(tr_template!("settings.editor.wrap_long_lines_to_fit_the")),
                    Self::render_switch(
                        "settings-soft-wrap",
                        label,
                        soft_wrap,
                        cx,
                        Self::toggle_soft_wrap,
                    ),
                    cx,
                )
            },
        );
        self.add_sticky_scroll_rows(text, cx);
        self.add_editor_marker_rows(text, cx);
        text.row(
            tr!("settings.shared.format_on_save"),
            &["formatter", "format document"],
            |label| {
                let enabled = self.config.format_on_save;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.format_the_document_with_its_formatter"),
                    Self::render_switch(
                        "settings-format-on-save",
                        label,
                        enabled,
                        cx,
                        |this, _, cx| this.toggle_format_on_save(cx),
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.editor.missing_formatter_prompts"),
            &["formatter", "don't show again", "install", "reset"],
            |label| {
                let dismissed = &self.config.formatter_prompts_dismissed;
                let description = if dismissed.is_empty() {
                    tr!("settings.editor.format_on_save_asks_to_install").to_owned()
                } else {
                    tr!(
                        "settings.editor.format_on_save_does_not_ask",
                        dismissed = dismissed.join(", ")
                    )
                };
                self.render_setting_row(
                    label,
                    description,
                    Button::new("settings-reset-formatter-prompts")
                        .small()
                        .label(tr!("common.reset"))
                        .disabled(dismissed.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| reset_formatter_prompts(this, cx))),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.editor.always_wrap_file_extensions"),
            &["always wrap extensions", "soft wrap", "md", "txt"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.editor.keep_soft_wrap_enabled_for_these"),
                    setting_field(11.0, Input::new(&settings.wrap_extensions_input)),
                    cx,
                )
            },
        );
    }

    /// Rows for the faint markers drawn over code: whitespace and indent guides.
    fn add_editor_marker_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr!("settings.shared.show_whitespace"),
            &["whitespace", "spaces", "tabs", "invisibles", "trailing"],
            |label| {
                let show = self.config.show_whitespace;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.draw_faint_markers_for_spaces_and"),
                    Self::render_switch(
                        "settings-show-whitespace",
                        label,
                        show,
                        cx,
                        Self::toggle_show_whitespace,
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.indent_guides"),
            &["indentation", "guides", "vertical lines"],
            |label| {
                let enabled = self.config.indent_guides;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.show_a_vertical_line_per_indentation"),
                    Self::render_switch(
                        "settings-indent-guides",
                        label,
                        enabled,
                        cx,
                        Self::toggle_indent_guides,
                    ),
                    cx,
                )
            },
        );
    }

    fn add_sticky_scroll_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr!("settings.shared.sticky_scroll"),
            &["sticky", "pinned", "scope", "function", "class", "header"],
            |label| {
                let enabled = self.config.sticky_scroll;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.keep_the_first_line_of_the"),
                    Self::render_switch(
                        "settings-sticky-scroll",
                        label,
                        enabled,
                        cx,
                        Self::toggle_sticky_scroll,
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.sticky_scroll_max_lines"),
            &["sticky", "pinned", "scope", "lines"],
            |label| {
                let lines = self.config.sticky_scroll_max_lines;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.most_scope_lines_pinned_at_once"),
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(Self::render_step_button(
                            "settings-sticky-scroll-dec",
                            "−",
                            cx,
                            |this, _, cx| this.adjust_sticky_scroll_max_lines(-1, cx),
                        ))
                        .child(
                            div()
                                .w(rems(3.25))
                                .flex()
                                .justify_center()
                                .text_xs()
                                .child(lines.to_string()),
                        )
                        .child(Self::render_step_button(
                            "settings-sticky-scroll-inc",
                            "+",
                            cx,
                            |this, _, cx| this.adjust_sticky_scroll_max_lines(1, cx),
                        )),
                    cx,
                )
            },
        );
    }

    /// Toggles for bracket pair colors, surrounding the selection, and snippets in completion.
    fn add_code_toggle_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr!("settings.shared.bracket_pair_colors"),
            &[
                "bracket",
                "brackets",
                "pair",
                "parentheses",
                "nesting",
                "rainbow",
                "color",
            ],
            |label| {
                let enabled = self.config.bracket_pair_colors;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.color_matching_and_in_code_by"),
                    Self::render_switch(
                        "settings-bracket-pair-colors",
                        label,
                        enabled,
                        cx,
                        |this, _, cx| this.toggle_bracket_pair_colors(cx),
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.surround_selection_with_quotes_and"),
            &[
                "surround",
                "wrap",
                "selection",
                "quotes",
                "brackets",
                "parentheses",
                "auto close",
            ],
            |label| {
                let enabled = self.config.surround_selection;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.typing_a_quote_or_an_opening"),
                    Self::render_switch(
                        "settings-surround-selection",
                        label,
                        enabled,
                        cx,
                        Self::toggle_surround_selection,
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.snippets_in_completion"),
            &[
                "snippets",
                "snippet",
                "completion",
                "placeholders",
                "templates",
            ],
            |label| {
                let enabled = self.config.snippets;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.offer_user_and_project_snippets_in"),
                    Self::render_switch(
                        "settings-snippets",
                        label,
                        enabled,
                        cx,
                        Self::toggle_snippets,
                    ),
                    cx,
                )
            },
        );
    }

    fn add_editor_feature_rows(
        &self,
        text: &mut SettingsSection<'_>,
        settings: &SettingsModalState,
        cx: &Context<'_, Self>,
    ) {
        text.row(
            tr!("settings.editor.color_picker_file_extensions"),
            &[
                "color picker",
                "color",
                "swatch",
                "extensions",
                "json",
                "css",
                "hex",
            ],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.editor.limit_inline_color_previews_to_these"),
                    setting_field(11.0, Input::new(&settings.color_picker_extensions_input)),
                    cx,
                )
            },
        );
        self.add_symbol_rows(text, cx);
        self.add_minimap_rows(text, cx);
        self.add_code_toggle_rows(text, cx);
        super::language_tools::add_rows(self, text, cx);
        super::language_tools::add_formatter_rows(self, text, cx);
    }

    /// Symbol navigation and the project symbols in the completion menu, which depend on it.
    fn add_symbol_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr!("settings.shared.symbol_search_go_to_definition"),
            &[
                "symbol",
                "symbols",
                "go to definition",
                "hover",
                "cmd click",
                "f12",
                "index",
                "navigation",
            ],
            |label| {
                let enabled = self.config.symbol_navigation;
                self.render_setting_row(
                    label,
                    shortcut_text(tr_template!("settings.editor.symbol_navigation_hint")),
                    Self::render_switch(
                        "settings-symbol-navigation",
                        label,
                        enabled,
                        cx,
                        Self::toggle_symbol_navigation,
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.project_symbols_in_completions"),
            &[
                "symbol",
                "symbols",
                "completion",
                "autocomplete",
                "functions",
                "classes",
                "types",
                "constants",
            ],
            |label| {
                let available = self.config.symbol_navigation;
                let enabled = available && self.config.symbol_completions;
                self.render_setting_row(
                    label,
                    if available {
                        tr!("settings.editor.offer_functions_classes_types_and")
                    } else {
                        tr!("settings.editor.needs_symbol_search_go_to_definition")
                    },
                    Self::render_switch(
                        "settings-symbol-completions",
                        label,
                        enabled,
                        cx,
                        Self::toggle_symbol_completions,
                    ),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.outline_in_sidebar"),
            &["outline", "sidebar", "symbols", "structure", "tab"],
            |label| {
                let enabled = self.config.outline_sidebar;
                self.render_setting_row(
                    label,
                    shortcut_text(tr_template!(
                        "settings.editor.offer_the_outline_tab_with_the"
                    )),
                    Self::render_switch(
                        "settings-outline-sidebar",
                        label,
                        enabled,
                        cx,
                        move |this, _, cx| this.set_outline_sidebar(!enabled, cx),
                    ),
                    cx,
                )
            },
        );
    }

    fn render_image_toolbar_position_row(
        &self,
        label: &'static str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let pos = self.config.image_toolbar_position;
        self.render_setting_row(
            label,
            tr!("settings.editor.place_the_image_svg_preview_bar"),
            button_group()
                .child(Self::render_pill_choice(
                    "settings-image-toolbar-top",
                    tr!("settings.editor.top"),
                    pos == ImageToolbarPosition::Top,
                    cx,
                    |this, _, cx| {
                        this.set_image_toolbar_position(ImageToolbarPosition::Top, cx);
                    },
                ))
                .child(Self::render_pill_choice(
                    "settings-image-toolbar-bottom",
                    tr!("settings.editor.bottom"),
                    pos == ImageToolbarPosition::Bottom,
                    cx,
                    |this, _, cx| {
                        this.set_image_toolbar_position(ImageToolbarPosition::Bottom, cx);
                    },
                )),
            cx,
        )
    }

    fn add_indentation_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr!("settings.shared.indentation"),
            &["indent_with_tabs", "tabs", "spaces", "hard tabs"],
            |label| {
                let choice = |id, title, tabs| {
                    Self::render_pill_choice(
                        id,
                        title,
                        self.config.indent_with_tabs == tabs,
                        cx,
                        move |this, _, cx| this.set_indent_with_tabs(tabs, cx),
                    )
                };
                self.render_setting_row(
                    label,
                    tr!("settings.editor.use_spaces_or_tabs_unless_editorconfig"),
                    button_group()
                        .child(choice(
                            "settings-indent-spaces",
                            tr!("settings.editor.spaces"),
                            false,
                        ))
                        .child(choice(
                            "settings-indent-tabs",
                            tr!("settings.editor.tabs"),
                            true,
                        )),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.tab_size"),
            &["indentation", "spaces", "tab_size"],
            |label| self.render_editor_tab_size_row(label, cx),
        );
    }

    fn render_editor_tab_size_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let tab_size = self.config.tab_size;
        self.render_setting_row(
            label,
            tr!("settings.editor.columns_per_indentation_level"),
            button_group()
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

    fn render_settings_tab_bar_rows(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section = SettingsSection::new(tr!("settings.editor.tabs"), query, &["tab bar"]);
        section.row(
            tr!("settings.shared.preview_tabs"),
            &["temporary tabs", "reuse tabs"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.editor.reuse_a_preview_tab_when_browsing"),
                    Self::render_switch(
                        "settings-preview-tabs",
                        label,
                        self.config.preview_tabs,
                        cx,
                        |this, _, cx| this.toggle_preview_tabs(cx),
                    ),
                    cx,
                )
            },
        );
        section.row(tr!("settings.shared.tab_icons"), &["file icons"], |label| {
            self.render_setting_row(
                label,
                tr!("settings.editor.show_file_icons_on_open_editor"),
                Self::render_switch(
                    "settings-tab-icons",
                    label,
                    self.config.show_tab_icons,
                    cx,
                    |this, _, cx| this.toggle_tab_icons(cx),
                ),
                cx,
            )
        });
        section.row(
            tr!("settings.shared.tab_close_button"),
            &["close tabs"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.editor.show_close_button_on_open_editor"),
                    Self::render_switch(
                        "settings-tab-close-btn",
                        label,
                        self.config.show_tab_close_button,
                        cx,
                        |this, _, cx| this.toggle_tab_close_button(cx),
                    ),
                    cx,
                )
            },
        );
        section.row(tr!("settings.shared.new_tab_button"), &["plus"], |label| {
            self.render_setting_row(
                label,
                tr!("settings.editor.show_button_in_the_editor_tab"),
                Self::render_switch(
                    "settings-tab-bar-plus",
                    label,
                    self.config.show_tab_bar_new_button,
                    cx,
                    |this, _, cx| this.toggle_tab_bar_new_button(cx),
                ),
                cx,
            )
        });
        section.finish(cx.theme().muted_foreground)
    }

    /// Adds the **Minimap** and **Minimap width** rows to the editor settings.
    fn add_minimap_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr!("settings.shared.minimap"),
            &["overview", "scroll map", "code map"],
            |label| {
                let enabled = self.config.minimap;
                self.render_setting_row(
                    label,
                    tr!("settings.editor.show_a_scaled_down_overview_of"),
                    Self::render_switch("settings-minimap", label, enabled, cx, |this, _, cx| {
                        this.toggle_minimap(cx);
                    }),
                    cx,
                )
            },
        );
        text.row(
            tr!("settings.shared.minimap_width"),
            &["overview", "minimap size"],
            |label| self.render_minimap_width_row(label, cx),
        );
    }

    fn render_minimap_width_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let steps = div()
            .flex()
            .items_center()
            .gap_1()
            .child(Self::render_step_button(
                "settings-minimap-width-dec",
                "−",
                cx,
                |this, _, cx| this.step_minimap_width(false, cx),
            ))
            .child(
                div()
                    .w(rems(3.25))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .text_color(cx.theme().foreground)
                    .child(tr!(
                        "settings.editor.px",
                        minimap_width = format_args!("{:.0}", self.config.minimap_width)
                    )),
            )
            .child(Self::render_step_button(
                "settings-minimap-width-inc",
                "+",
                cx,
                |this, _, cx| this.step_minimap_width(true, cx),
            ));
        self.render_setting_row(
            label,
            tr!("settings.editor.width_of_the_minimap_in_pixels"),
            steps,
            cx,
        )
    }
}
