use super::SettingsModalState;
use super::section::{SettingsSection, settings_page};
use crate::actions::shortcut_text;
use crate::workspace::CresoWorkspace;
use crate::workspace::formatting::reset_formatter_prompts;
use creso_core::ImageToolbarPosition;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable as _, input::Input};
use gpui_kit::{Context, Div, ParentElement, Styled, div, rems};

const EDITORCONFIG_HINT: &str = "Follow a project's .editorconfig: indentation per file; line endings on every save; trailing whitespace and final newline on {save_file}";
const EDITORCONFIG_KEYWORDS: &[&str] = &[
    "editorconfig",
    ".editorconfig",
    "indentation",
    "line endings",
    "trailing whitespace",
    "final newline",
];
const SYMBOL_NAVIGATION_HINT: &str = "Enable symbol indexing, Quick Open symbol search (@ / #), hover previews, and Go to Definition ({click}Click / {go_to_definition})";

impl CresoWorkspace {
    pub(super) fn render_settings_editor_section(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let mut text = SettingsSection::new("Text", query, &[]);
        self.add_font_settings(&mut text, cx);
        self.add_editor_behavior_rows(&mut text, settings, cx);
        self.add_editor_feature_rows(&mut text, settings, cx);

        let mut previews =
            SettingsSection::new("Previews", query, &["image", "svg", "pdf", "video"]);
        previews.row(
            "Preview toolbar position",
            &["top", "bottom", "toolbar"],
            |label| self.render_image_toolbar_position_row(label, cx),
        );
        previews.row("Autoplay videos", &["video", "mp4", "play"], |label| {
            let enabled = self.config.autoplay_videos;
            self.render_setting_row(
                label,
                "Start playing a video as soon as its tab opens",
                Self::render_pill_choice(
                    "settings-autoplay-videos",
                    if enabled { "On" } else { "Off" },
                    enabled,
                    cx,
                    |this, _, cx| this.toggle_autoplay_videos(cx),
                ),
                cx,
            )
        });

        let mut extensions = SettingsSection::new("Extension editors", query, &["extensions"]);
        extensions.row("Recover unsaved edits", &["crash", "recovery", "hex", "tables", "image"], |label| {
            let enabled = self.config.extension_editor_recovery;
            self.render_setting_row(
                label,
                "Keep edits in memory if a supported extension stops. Applies to newly opened tabs.",
                Self::render_pill_choice(
                    "settings-extension-editor-recovery",
                    if enabled { "On" } else { "Off" },
                    enabled,
                    cx,
                    |this, _, cx| this.toggle_extension_editor_recovery(cx),
                ),
                cx,
            )
        });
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
        text.row("Tab size", &["indentation", "spaces"], |label| {
            self.render_editor_tab_size_row(label, cx)
        });
        text.row("EditorConfig", EDITORCONFIG_KEYWORDS, |label| {
            let enabled = self.config.editorconfig;
            self.render_setting_row(
                label,
                shortcut_text(EDITORCONFIG_HINT),
                Self::render_pill_choice(
                    "settings-editorconfig",
                    if enabled { "On" } else { "Off" },
                    enabled,
                    cx,
                    Self::toggle_editorconfig,
                ),
                cx,
            )
        });
        text.row("Soft wrap", &["word wrap", "line wrapping"], |label| {
            let soft_wrap = self.config.soft_wrap;
            self.render_setting_row(
                label,
                shortcut_text("Wrap long lines to fit the editor ({toggle_soft_wrap})"),
                Self::render_pill_choice(
                    "settings-soft-wrap",
                    if soft_wrap { "On" } else { "Off" },
                    soft_wrap,
                    cx,
                    Self::toggle_soft_wrap,
                ),
                cx,
            )
        });
        self.add_sticky_scroll_rows(text, cx);
        self.add_editor_marker_rows(text, cx);
        text.row(
            "Format on save",
            &["formatter", "format document"],
            |label| {
                let enabled = self.config.format_on_save;
                self.render_setting_row(
                    label,
                    "Format the document with its formatter when you save it (not on autosave)",
                    Self::render_pill_choice(
                        "settings-format-on-save",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        |this, _, cx| this.toggle_format_on_save(cx),
                    ),
                    cx,
                )
            },
        );
        text.row(
            "Missing formatter prompts",
            &["formatter", "don't show again", "install", "reset"],
            |label| {
                let dismissed = &self.config.formatter_prompts_dismissed;
                let description = if dismissed.is_empty() {
                    "Format on save asks to install a formatter that is not installed".to_owned()
                } else {
                    format!(
                        "Format on save does not ask about: {}",
                        dismissed.join(", ")
                    )
                };
                self.render_setting_row(
                    label,
                    description,
                    Button::new("settings-reset-formatter-prompts")
                        .small()
                        .label("Reset")
                        .disabled(dismissed.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| reset_formatter_prompts(this, cx))),
                    cx,
                )
            },
        );
        text.row(
            "Always wrap file extensions",
            &["always wrap extensions", "soft wrap", "md", "txt"],
            |label| {
                self.render_setting_row(
                    label,
                    "Keep soft wrap enabled for these extensions even when off (comma-separated)",
                    div()
                        .w(rems(11.0))
                        .child(Input::new(&settings.wrap_extensions_input)),
                    cx,
                )
            },
        );
    }

    /// Rows for the faint markers drawn over code: whitespace and indent guides.
    fn add_editor_marker_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            "Show whitespace",
            &["whitespace", "spaces", "tabs", "invisibles", "trailing"],
            |label| {
                let show = self.config.show_whitespace;
                self.render_setting_row(
                    label,
                    "Draw faint markers for spaces and tabs",
                    Self::render_pill_choice(
                        "settings-show-whitespace",
                        if show { "On" } else { "Off" },
                        show,
                        cx,
                        Self::toggle_show_whitespace,
                    ),
                    cx,
                )
            },
        );
        text.row(
            "Indent guides",
            &["indentation", "guides", "vertical lines"],
            |label| {
                let enabled = self.config.indent_guides;
                self.render_setting_row(
                    label,
                    "Show a vertical line per indentation level in code editors",
                    Self::render_pill_choice(
                        "settings-indent-guides",
                        if enabled { "On" } else { "Off" },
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
            "Sticky scroll",
            &["sticky", "pinned", "scope", "function", "class", "header"],
            |label| {
                let enabled = self.config.sticky_scroll;
                self.render_setting_row(
                    label,
                    "Keep the first line of the enclosing function or class at the top while scrolling",
                    Self::render_pill_choice(
                        "settings-sticky-scroll",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        Self::toggle_sticky_scroll,
                    ),
                    cx,
                )
            },
        );
        text.row(
            "Sticky scroll max lines",
            &["sticky", "pinned", "scope", "lines"],
            |label| {
                let lines = self.config.sticky_scroll_max_lines;
                self.render_setting_row(
                    label,
                    "Most scope lines pinned at once (1–10)",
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
            "Bracket pair colors",
            &["bracket", "brackets", "pair", "parentheses", "nesting", "rainbow", "color"],
            |label| {
                let enabled = self.config.bracket_pair_colors;
                self.render_setting_row(
                    label,
                    "Color matching ( ), [ ] and { } in code by nesting depth, using the theme's colors",
                    Self::render_pill_choice(
                        "settings-bracket-pair-colors",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        |this, _, cx| this.toggle_bracket_pair_colors(cx),
                    ),
                    cx,
                )
            },
        );
        text.row(
            "Surround selection with quotes and brackets",
            &["surround", "wrap", "selection", "quotes", "brackets", "parentheses", "auto close"],
            |label| {
                let enabled = self.config.surround_selection;
                self.render_setting_row(
                    label,
                    "Typing a quote or an opening bracket with text selected wraps the selection instead of replacing it",
                    Self::render_pill_choice(
                        "settings-surround-selection",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        Self::toggle_surround_selection,
                    ),
                    cx,
                )
            },
        );
        text.row(
            "Snippets in completion",
            &["snippets", "snippet", "completion", "placeholders", "templates"],
            |label| {
                let enabled = self.config.snippets;
                self.render_setting_row(
                    label,
                    "Offer user and project snippets in the completion menu (Snippets: Configure Snippets)",
                    Self::render_pill_choice(
                        "settings-snippets",
                        if enabled { "On" } else { "Off" },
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
            "Color picker file extensions",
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
                    "Limit inline color previews to these extensions (comma-separated; empty = all files)",
                    div()
                        .w(rems(11.0))
                        .child(Input::new(&settings.color_picker_extensions_input)),
                    cx,
                )
            },
        );
        self.add_symbol_rows(text, cx);
        self.add_minimap_rows(text, cx);
        self.add_code_toggle_rows(text, cx);
        super::language_tools::add_rows(self, text, cx);
        super::language_tools::add_formatter_rows(self, text, cx);
        text.row(
            "Git inline blame",
            &["git", "blame", "author", "history", "commit"],
            |label| {
                let inline_blame = self.config.git.inline_blame;
                self.render_setting_row(
                    label,
                    "Show author, relative date, and commit summary at the end of the active line",
                    Self::render_pill_choice(
                        "settings-git-inline-blame",
                        if inline_blame { "On" } else { "Off" },
                        inline_blame,
                        cx,
                        Self::toggle_inline_blame,
                    ),
                    cx,
                )
            },
        );
    }

    /// Symbol navigation and the project symbols in the completion menu, which depend on it.
    fn add_symbol_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            "Symbol search & Go to Definition",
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
                    shortcut_text(SYMBOL_NAVIGATION_HINT),
                    Self::render_pill_choice(
                        "settings-symbol-navigation",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        Self::toggle_symbol_navigation,
                    ),
                    cx,
                )
            },
        );
        text.row(
            "Project symbols in completions",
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
                        "Offer functions, classes, types, and constants from the whole project in the completion menu"
                    } else {
                        "Needs Symbol search & Go to Definition, which is off"
                    },
                    Self::render_pill_choice(
                        "settings-symbol-completions",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        Self::toggle_symbol_completions,
                    ),
                    cx,
                )
            },
        );
        text.row(
            "Outline in sidebar",
            &["outline", "sidebar", "symbols", "structure", "tab"],
            |label| {
                let enabled = self.config.outline_sidebar;
                self.render_setting_row(
                    label,
                    shortcut_text(
                        "Offer the Outline tab with the active file's symbols in the sidebar ({toggle_outline_panel})",
                    ),
                    Self::render_pill_choice(
                        "settings-outline-sidebar",
                        if enabled { "On" } else { "Off" },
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

    fn render_editor_tab_size_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let tab_size = self.config.tab_size;
        self.render_setting_row(
            label,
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

    fn render_settings_tab_bar_rows(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section = SettingsSection::new("Tabs", query, &["tab bar"]);
        section.row("Preview tabs", &["temporary tabs", "reuse tabs"], |label| {
            self.render_setting_row(
                label,
                "Reuse a preview tab when browsing. Editing the file keeps its tab open.",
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
            )
        });
        section.row("Tab icons", &["file icons"], |label| {
            self.render_setting_row(
                label,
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
            )
        });
        section.row("Tab close button", &["close tabs"], |label| {
            self.render_setting_row(
                label,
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
            )
        });
        section.row("New tab button", &["plus"], |label| {
            self.render_setting_row(
                label,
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
            )
        });
        section.finish(cx.theme().muted_foreground)
    }

    /// Adds the **Minimap** and **Minimap width** rows to the editor settings.
    fn add_minimap_rows(&self, text: &mut SettingsSection<'_>, cx: &Context<'_, Self>) {
        text.row(
            "Minimap",
            &["overview", "scroll map", "code map"],
            |label| {
                let enabled = self.config.minimap;
                self.render_setting_row(
                    label,
                    "Show a scaled-down overview of the file at the right edge of each editor",
                    Self::render_pill_choice(
                        "settings-minimap",
                        if enabled { "On" } else { "Off" },
                        enabled,
                        cx,
                        |this, _, cx| this.toggle_minimap(cx),
                    ),
                    cx,
                )
            },
        );
        text.row("Minimap width", &["overview", "minimap size"], |label| {
            self.render_minimap_width_row(label, cx)
        });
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
                    .child(format!("{:.0} px", self.config.minimap_width)),
            )
            .child(Self::render_step_button(
                "settings-minimap-width-inc",
                "+",
                cx,
                |this, _, cx| this.step_minimap_width(true, cx),
            ));
        self.render_setting_row(label, "Width of the minimap in pixels", steps, cx)
    }
}
