//! Native GPUI Settings modal opened from the macOS menu bar (`CresoEdit → Settings…`, `⌘,`).

mod agents;
mod appearance;
mod controls;
mod editor;
mod font;
mod git;
mod icons;
mod keybindings;
mod languages;
mod sidebar;
mod speech;
#[cfg(target_os = "macos")]
mod updates;

use creso_core::language_addons::{ADDONS, AddonSpec};
use gpui_kit::component::{
    ActiveTheme,
    input::{Input, InputState},
};
use gpui_kit::{
    Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, div, prelude::FluentBuilder as _, px,
    relative, rems,
};

use crate::workspace::CresoWorkspace;

/// Active category inside the Settings modal sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsCategory {
    #[default]
    Appearance,
    Font,
    Icons,
    Sidebar,
    Editor,
    Languages,
    Git,
    Agents,
    Speech,
    #[cfg(target_os = "macos")]
    Updates,
    Shortcuts,
}

/// Interactive state backing the Settings modal.
pub(crate) struct SettingsModalState {
    pub(crate) category: SettingsCategory,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) wrap_extensions_input: Entity<InputState>,
    pub(crate) recording_action: Option<&'static str>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

const SETTINGS_CATEGORIES: &[(SettingsCategory, &str)] = &[
    (SettingsCategory::Appearance, "Appearance"),
    (SettingsCategory::Font, "Font"),
    (SettingsCategory::Icons, "Icons"),
    (SettingsCategory::Sidebar, "Sidebar"),
    (SettingsCategory::Editor, "Editor"),
    (SettingsCategory::Languages, "Languages"),
    (SettingsCategory::Git, "Git"),
    (SettingsCategory::Agents, "Agents"),
    (SettingsCategory::Speech, "Speech"),
    #[cfg(target_os = "macos")]
    (SettingsCategory::Updates, "Updates"),
    (SettingsCategory::Shortcuts, "Shortcuts"),
];

fn settings_query_matches(query: &str, haystacks: &[&str]) -> bool {
    if query.is_empty() {
        return true;
    }
    haystacks
        .iter()
        .any(|hay| hay.to_ascii_lowercase().contains(query))
}

fn speech_category_matches(query: &str) -> bool {
    settings_query_matches(
        query,
        &[
            "speech",
            "dictation",
            "voice",
            "whisper",
            "microphone",
            "local",
            "system",
            "model",
            "transcribe",
            "tts",
            "read aloud",
            "piper",
            "speak",
        ],
    )
}

fn git_category_matches(query: &str) -> bool {
    settings_query_matches(
        query,
        &[
            "git",
            "scm",
            "changes",
            "path",
            "file name",
            "filename",
            "basename",
            "display",
            "git file display",
        ],
    )
}

fn language_matches(spec: &AddonSpec, query: &str) -> bool {
    settings_query_matches(
        query,
        &[
            spec.name,
            spec.id,
            spec.file_types,
            "languages",
            "language add-ons",
            "syntax highlighting",
        ],
    )
}

#[cfg(target_os = "macos")]
fn updates_category_matches(query: &str) -> bool {
    settings_query_matches(
        query,
        &[
            "updates",
            "update",
            "version",
            "sparkle",
            "auto check",
            "automatic",
            "install",
            "relaunch",
            "release",
        ],
    )
}

impl CresoWorkspace {
    /// Renders the centered Settings modal with category sidebar and search.
    pub(crate) fn render_settings_card(
        &self,
        settings: &SettingsModalState,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let query = settings
            .search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let searching = !query.is_empty();

        let content = if searching {
            self.render_settings_search_results(settings, &query, cx)
                .into_any_element()
        } else {
            match settings.category {
                SettingsCategory::Appearance => self
                    .render_settings_appearance_section(&query, cx)
                    .into_any_element(),
                SettingsCategory::Font => self.render_settings_fonts(&query, cx).into_any_element(),
                SettingsCategory::Icons => {
                    self.render_settings_icons(&query, cx).into_any_element()
                }
                SettingsCategory::Sidebar => self
                    .render_settings_sidebar_section(&query, cx)
                    .into_any_element(),
                SettingsCategory::Editor => self
                    .render_settings_editor_section(settings, &query, cx)
                    .into_any_element(),
                SettingsCategory::Languages => {
                    self.render_settings_languages(cx).into_any_element()
                }
                SettingsCategory::Git => self
                    .render_settings_git_section(&query, cx)
                    .into_any_element(),
                SettingsCategory::Agents => self.render_settings_agents(cx).into_any_element(),
                SettingsCategory::Speech => self.render_settings_speech(cx).into_any_element(),
                #[cfg(target_os = "macos")]
                SettingsCategory::Updates => self
                    .render_settings_updates_section(&query, cx)
                    .into_any_element(),
                SettingsCategory::Shortcuts => self
                    .render_settings_shortcuts_tab(settings, &query, cx)
                    .into_any_element(),
            }
        };

        div()
            .id("settings-modal-card")
            .track_focus(&settings.focus_handle)
            .flex()
            .flex_col()
            .w(rems(52.0))
            .max_w(relative(0.94))
            .h(rems(34.0))
            .max_h(relative(0.88))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .p_4()
            .gap_3()
            .on_click(|_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(Self::handle_settings_key_down))
            .child(Self::render_settings_header(settings, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap_3()
                    .child(self.render_settings_category_nav(settings, &query, cx))
                    .child(
                        div()
                            .id("settings-modal-scroll")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .gap_3()
                            .pr_1()
                            .child(content),
                    ),
            )
            .child(Self::render_settings_footer(cx))
    }

    fn render_settings_header(settings: &SettingsModalState, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let body_text = theme.popover_foreground;
        let muted_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_shrink_0()
            .gap_3()
            .pb_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_shrink_0()
                    .child(div().text_sm().text_color(body_text).child("Settings"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_text)
                            .child("Saved to config.toml"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .max_w(rems(22.0))
                    .child(Input::new(&settings.search_input)),
            )
            .child(
                div()
                    .id("settings-close-x")
                    .flex_shrink_0()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(muted_text)
                    .hover(move |s| s.bg(hover_surface).text_color(body_text))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_modal(window, cx);
                    }))
                    .child("×"),
            )
    }

    fn render_settings_category_nav(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let searching = !query.is_empty();
        let mut nav = div()
            .id("settings-category-nav")
            .flex()
            .flex_col()
            .w(rems(9.5))
            .flex_shrink_0()
            .gap_0p5()
            .pr_2()
            .border_r_1()
            .border_color(theme.border);

        for &(category, label) in SETTINGS_CATEGORIES {
            let has_matches = if searching {
                self.category_has_matches(category, query)
            } else {
                true
            };
            if searching && !has_matches {
                continue;
            }
            let active = !searching && settings.category == category;
            nav = nav.child(Self::render_category_nav_item(
                category,
                label,
                active,
                searching && has_matches,
                cx,
            ));
        }

        nav
    }

    fn render_category_nav_item(
        category: SettingsCategory,
        label: &'static str,
        active: bool,
        match_hint: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let active_surface = theme.primary;
        let active_text = theme.primary_foreground;
        let idle_text = theme.popover_foreground;
        let hover_surface = theme.secondary_hover;
        let id = match category {
            SettingsCategory::Appearance => "settings-nav-appearance",
            SettingsCategory::Font => "settings-nav-font",
            SettingsCategory::Icons => "settings-nav-icons",
            SettingsCategory::Sidebar => "settings-nav-sidebar",
            SettingsCategory::Editor => "settings-nav-editor",
            SettingsCategory::Languages => "settings-nav-languages",
            SettingsCategory::Git => "settings-nav-git",
            SettingsCategory::Agents => "settings-nav-agents",
            SettingsCategory::Speech => "settings-nav-speech",
            #[cfg(target_os = "macos")]
            SettingsCategory::Updates => "settings-nav-updates",
            SettingsCategory::Shortcuts => "settings-nav-shortcuts",
        };

        div()
            .id(id)
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .text_xs()
            .bg(if active {
                active_surface
            } else {
                theme.popover
            })
            .text_color(if active {
                active_text
            } else if match_hint {
                theme.primary
            } else {
                idle_text
            })
            .hover(move |s| {
                if active {
                    s.bg(active_surface)
                } else {
                    s.bg(hover_surface).text_color(idle_text)
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_settings_category(category, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(label)
                    .when(match_hint && !active, |row| {
                        row.child(div().w(px(5.0)).h(px(5.0)).rounded_full().bg(theme.primary))
                    }),
            )
    }

    fn category_has_matches(&self, category: SettingsCategory, query: &str) -> bool {
        match category {
            SettingsCategory::Appearance => {
                settings_query_matches(query, &["appearance", "color", "theme", "scheme"])
                    || settings_query_matches(
                        query,
                        &[
                            "color scheme",
                            "preview and select",
                            "themes",
                            "interface zoom",
                            "zoom",
                            "scale",
                        ],
                    )
            }
            SettingsCategory::Font => settings_query_matches(
                query,
                &["font", "editor font", "monospace", "font size", "typeface"],
            ),
            SettingsCategory::Icons => settings_query_matches(
                query,
                &["icon", "icons", "icon pack", "folder icons", "file icons"],
            ),
            SettingsCategory::Sidebar => settings_query_matches(
                query,
                &[
                    "sidebar",
                    "position",
                    "show sidebar",
                    "confirm",
                    "deletion",
                    "delete",
                    "explorer",
                ],
            ),
            SettingsCategory::Editor => settings_query_matches(
                query,
                &[
                    "editor",
                    "tab size",
                    "indent",
                    "soft wrap",
                    "wrap",
                    "extensions",
                    "autosave",
                    "tab icons",
                    "close button",
                    "new tab",
                    "image",
                    "toolbar",
                    "preview",
                    "svg",
                    "log",
                    "logging",
                    "log level",
                    "debug",
                    "trace",
                    "diagnostics",
                ],
            ),
            SettingsCategory::Languages => ADDONS.iter().any(|spec| language_matches(spec, query)),
            SettingsCategory::Git => git_category_matches(query),
            SettingsCategory::Agents => settings_query_matches(
                query,
                &[
                    "agents",
                    "ai",
                    "llm",
                    "antigravity",
                    "agy",
                    "codex",
                    "cursor",
                    "cli",
                    "account",
                    "usage",
                    "model",
                    "agent input font size",
                    "composer",
                    "network",
                    "github",
                    "sandbox",
                    "git push",
                    "commit",
                    "commit message",
                    "git commit",
                ],
            ),
            SettingsCategory::Speech => speech_category_matches(query),
            #[cfg(target_os = "macos")]
            SettingsCategory::Updates => updates_category_matches(query),
            SettingsCategory::Shortcuts => self.shortcut_matches_exist(query),
        }
    }

    fn render_settings_search_results(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let mut body = div().flex().flex_col().gap_4();
        let mut any = false;

        for &(category, label) in SETTINGS_CATEGORIES {
            if !self.category_has_matches(category, query) {
                continue;
            }
            any = true;
            let section = match category {
                SettingsCategory::Appearance => self.render_settings_appearance_section(query, cx),
                SettingsCategory::Font => self.render_settings_fonts(query, cx),
                SettingsCategory::Icons => self.render_settings_icons(query, cx),
                SettingsCategory::Sidebar => self.render_settings_sidebar_section(query, cx),
                SettingsCategory::Editor => {
                    self.render_settings_editor_section(settings, query, cx)
                }
                SettingsCategory::Languages => self.render_settings_languages(cx),
                SettingsCategory::Git => self.render_settings_git_section(query, cx),
                SettingsCategory::Agents => self.render_settings_agents(cx),
                SettingsCategory::Speech => self.render_settings_speech(cx),
                #[cfg(target_os = "macos")]
                SettingsCategory::Updates => self.render_settings_updates_section(query, cx),
                SettingsCategory::Shortcuts => {
                    self.render_settings_shortcuts_tab(settings, query, cx)
                }
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(label.to_ascii_uppercase()),
                    )
                    .child(section),
            );
        }

        if !any {
            body = body.child(
                div()
                    .px_2()
                    .py_4()
                    .text_xs()
                    .text_color(muted)
                    .child("No settings match your search."),
            );
        }

        body
    }

    fn render_settings_footer(cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let btn_surface = theme.secondary;
        let btn_hover = theme.secondary_hover;
        let btn_text = theme.secondary_foreground;

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_shrink_0()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("settings-open-toml")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(btn_surface)
                    .text_xs()
                    .text_color(btn_text)
                    .hover(move |s| s.bg(btn_hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_modal(window, cx);
                        this.open_settings_file(window, cx);
                    }))
                    .child("Open config.toml in editor"),
            )
            .child(
                div()
                    .id("settings-done-btn")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(theme.primary)
                    .text_xs()
                    .text_color(theme.primary_foreground)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.dismiss_modal(window, cx);
                    }))
                    .child("Done (Esc)"),
            )
    }
}
