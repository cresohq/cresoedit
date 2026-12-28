mod minimap;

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
        let mut text = SettingsSection::new(tr_key!("settings.editor.text"), query, &[]);
        self.add_font_settings(&mut text, cx);
        self.add_editor_behavior_rows(&mut text, settings, cx);
        self.add_editor_feature_rows(&mut text, settings, cx);

        let mut previews = SettingsSection::new(
            tr_key!("settings.editor.previews"),
            query,
            &["image", "svg", "video"],
        );
        previews.row(
            tr_key!("settings.shared.preview_toolbar_position"),
            &["top", "bottom", "toolbar"],
            |label| self.render_image_toolbar_position_row(label, cx),
        );
        previews.row(
            tr_key!("settings.shared.autoplay_videos"),
            &["video", "mp4", "play"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.start_playing_a_video_as_soon"),
                    "settings-autoplay-videos",
                    self.config.autoplay_videos,
                    cx,
                    |this, _, cx| this.toggle_autoplay_videos(cx),
                )
            },
        );

        let mut extensions = SettingsSection::new(
            tr_key!("settings.editor.extension_editors"),
            query,
            &["extensions"],
        );
        extensions.row(
            tr_key!("settings.shared.recover_unsaved_edits"),
            &["crash", "recovery", "hex", "tables", "image"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.keep_edits_in_memory_if_a"),
                    "settings-extension-editor-recovery",
                    self.config.extension_editor_recovery,
                    cx,
                    |this, _, cx| this.toggle_extension_editor_recovery(cx),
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
            tr_key!("settings.shared.editorconfig"),
            EDITORCONFIG_KEYWORDS,
            |label| {
                self.render_toggle_row(
                    label,
                    shortcut_text(tr_template!("settings.editor.editorconfig_hint")),
                    "settings-editorconfig",
                    self.config.editorconfig,
                    cx,
                    Self::toggle_editorconfig,
                )
            },
        );
        text.row(
            tr_key!("settings.shared.soft_wrap"),
            &["word wrap", "line wrapping"],
            |label| {
                self.render_toggle_row(
                    label,
                    shortcut_text(tr_template!("settings.editor.wrap_long_lines_to_fit_the")),
                    "settings-soft-wrap",
                    self.config.soft_wrap,
                    cx,
                    Self::toggle_soft_wrap,
                )
            },
        );
        self.add_sticky_scroll_rows(text, cx);
        self.add_editor_marker_rows(text, cx);
        text.row(
            tr_key!("settings.shared.format_on_save"),
            &["formatter", "format document"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.format_the_document_with_its_formatter"),
                    "settings-format-on-save",
                    self.config.format_on_save,
                    cx,
                    |this, _, cx| this.toggle_format_on_save(cx),
                )
            },
        );
        text.row(
            tr_key!("settings.editor.missing_formatter_prompts"),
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
            tr_key!("settings.editor.always_wrap_file_extensions"),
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
            tr_key!("settings.shared.show_whitespace"),
            &["whitespace", "spaces", "tabs", "invisibles", "trailing"],
            |label| {
                let show = self.config.show_whitespace;
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.draw_faint_markers_for_spaces_and"),
                    "settings-show-whitespace",
                    show,
                    cx,
                    Self::toggle_show_whitespace,
                )
            },
        );
        text.row(
            tr_key!("settings.shared.indent_guides"),
            &["indentation", "guides", "vertical lines"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.show_a_vertical_line_per_indentation"),
                    "settings-indent-guides",
                    self.config.indent_guides,
                    cx,
                    Self::toggle_indent_guides,
                )
            },
        );
    }

    fn add_sticky_scroll_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr_key!("settings.shared.sticky_scroll"),
            &["sticky", "pinned", "scope", "function", "class", "header"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.keep_the_first_line_of_the"),
                    "settings-sticky-scroll",
                    self.config.sticky_scroll,
                    cx,
                    Self::toggle_sticky_scroll,
                )
            },
        );
        text.row(
            tr_key!("settings.shared.sticky_scroll_max_lines"),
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
            tr_key!("settings.shared.bracket_pair_colors"),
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
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.color_matching_and_in_code_by"),
                    "settings-bracket-pair-colors",
                    self.config.bracket_pair_colors,
                    cx,
                    |this, _, cx| this.toggle_bracket_pair_colors(cx),
                )
            },
        );
        text.row(
            tr_key!("settings.shared.surround_selection_with_quotes_and"),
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
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.typing_a_quote_or_an_opening"),
                    "settings-surround-selection",
                    self.config.surround_selection,
                    cx,
                    Self::toggle_surround_selection,
                )
            },
        );
        text.row(
            tr_key!("settings.shared.snippets_in_completion"),
            &[
                "snippets",
                "snippet",
                "completion",
                "placeholders",
                "templates",
            ],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.offer_user_and_project_snippets_in"),
                    "settings-snippets",
                    self.config.snippets,
                    cx,
                    Self::toggle_snippets,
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
            tr_key!("settings.editor.color_picker_file_extensions"),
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
        minimap::add_minimap_rows(self, text, cx);
        self.add_code_toggle_rows(text, cx);
        super::language_tools::add_rows(self, text, cx);
        super::language_tools::add_formatter_rows(self, text, cx);
    }

    /// Symbol navigation and the project symbols in the completion menu, which depend on it.
    fn add_symbol_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            tr_key!("settings.shared.symbol_search_go_to_definition"),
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
                self.render_toggle_row(
                    label,
                    shortcut_text(tr_template!("settings.editor.symbol_navigation_hint")),
                    "settings-symbol-navigation",
                    self.config.symbol_navigation,
                    cx,
                    Self::toggle_symbol_navigation,
                )
            },
        );
        text.row(
            tr_key!("settings.shared.project_symbols_in_completions"),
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
                self.render_toggle_row(
                    label,
                    if available {
                        tr!("settings.editor.offer_functions_classes_types_and")
                    } else {
                        tr!("settings.editor.needs_symbol_search_go_to_definition")
                    },
                    "settings-symbol-completions",
                    enabled,
                    cx,
                    Self::toggle_symbol_completions,
                )
            },
        );
        text.row(
            tr_key!("settings.shared.outline_in_sidebar"),
            &["outline", "sidebar", "symbols", "structure", "tab"],
            |label| {
                let enabled = self.config.outline_sidebar;
                self.render_toggle_row(
                    label,
                    shortcut_text(tr_template!(
                        "settings.editor.offer_the_outline_tab_with_the"
                    )),
                    "settings-outline-sidebar",
                    enabled,
                    cx,
                    move |this, _, cx| this.set_outline_sidebar(!enabled, cx),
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
            tr_key!("settings.shared.indentation"),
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
            tr_key!("settings.shared.tab_size"),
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
        let mut section =
            SettingsSection::new(tr_key!("settings.editor.tabs"), query, &["tab bar"]);
        section.row(
            tr_key!("settings.shared.preview_tabs"),
            &["temporary tabs", "reuse tabs"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.reuse_a_preview_tab_when_browsing"),
                    "settings-preview-tabs",
                    self.config.preview_tabs,
                    cx,
                    |this, _, cx| this.toggle_preview_tabs(cx),
                )
            },
        );
        section.row(
            tr_key!("settings.shared.tab_icons"),
            &["file icons"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.show_file_icons_on_open_editor"),
                    "settings-tab-icons",
                    self.config.show_tab_icons,
                    cx,
                    |this, _, cx| this.toggle_tab_icons(cx),
                )
            },
        );
        section.row(
            tr_key!("settings.shared.tab_close_button"),
            &["close tabs"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.show_close_button_on_open_editor"),
                    "settings-tab-close-btn",
                    self.config.show_tab_close_button,
                    cx,
                    |this, _, cx| this.toggle_tab_close_button(cx),
                )
            },
        );
        section.row(
            tr_key!("settings.shared.new_tab_button"),
            &["plus"],
            |label| {
                self.render_toggle_row(
                    label,
                    tr!("settings.editor.show_button_in_the_editor_tab"),
                    "settings-tab-bar-plus",
                    self.config.show_tab_bar_new_button,
                    cx,
                    |this, _, cx| this.toggle_tab_bar_new_button(cx),
                )
            },
        );
        section.finish(cx.theme().muted_foreground)
    }
}
