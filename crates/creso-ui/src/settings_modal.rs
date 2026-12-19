//! Native GPUI Settings modal opened from the macOS menu bar (`CresoEdit → Settings…`, `⌘,`).

mod agent_picker;
mod agents;
mod appearance;
mod application;
mod controls;
mod delegation;
mod editor;
mod environments;
mod extensions;
mod files;
mod font;
mod handoff_files;
mod icons;
mod keybindings;
mod language_tools;
mod languages;
mod mcp_servers;
mod ollama;
pub(crate) use ollama::render_section as render_ollama_section;
mod profiles;
mod remote;
mod remote_projects;
mod routines;
pub(crate) mod section;
mod sidebar;
mod skills;
mod speech;
mod tasks;
mod updates;

use gpui_kit::component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{
    Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, div, prelude::FluentBuilder as _, px,
    relative, rems,
};
pub(crate) use mcp_servers::McpServerSettings;
pub(crate) use remote::{
    RemoteFirewallState, refresh_remote_firewall, remote_firewall_section_visible,
};
pub(crate) use remote_projects::SavedProjectFolders;
use remote_projects::{refresh_saved_project_folders, saved_projects_section_visible};
use section::settings_query_matches;
pub(crate) use skills::SkillSettings;

use crate::workspace::CresoWorkspace;

/// Active category inside the Settings modal sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsCategory {
    #[default]
    Editor,
    Appearance,
    Files,
    Shortcuts,
    Profiles,
    Tasks,
    Environments,
    Agents,
    Skills,
    Remote,
    Speech,
    Extensions,
    Application,
}

/// Interactive state backing the Settings modal.
pub(crate) struct SettingsModalState {
    pub(crate) category: SettingsCategory,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) wrap_extensions_input: Entity<InputState>,
    pub(crate) color_picker_extensions_input: Entity<InputState>,
    pub(crate) todo_markers_input: Entity<InputState>,
    pub(crate) remote_port_input: Entity<InputState>,
    pub(crate) remote_public_url_input: Entity<InputState>,
    pub(crate) account_code_form: Option<crate::agent_panel::AccountCodeForm>,
    /// Settings → Agents API key form, created when that page opens.
    pub(crate) api_key_form: Option<crate::agent_panel::ApiKeyForm>,
    /// Settings → Agents Ollama host field and model status, created when that page opens.
    pub(crate) ollama_form: Option<ollama::OllamaForm>,
    pub(crate) skills: SkillSettings,
    /// Settings → Agents → MCP servers editor.
    pub(crate) mcp_servers: McpServerSettings,
    pub(crate) recording_shortcut: Option<keybindings::ShortcutRecording>,
    /// Disk space of Local History, measured while its section is shown.
    pub(crate) local_history_usage: crate::local_history::LocalHistoryUsage,
    /// Lazy Linux firewall check for Remote Companion LAN access.
    pub(crate) remote_firewall: RemoteFirewallState,
    /// Saved project folders found on disk, checked off the UI thread while Remote is shown.
    pub(crate) remote_saved_folders: SavedProjectFolders,
    /// Settings → Environments editor, created when that page opens.
    pub(crate) environments: Option<Entity<crate::environments::EnvironmentEditor>>,
    /// Settings → Extensions editor, created when that page opens.
    pub(crate) extensions: Option<Entity<crate::extension_settings::ExtensionSettingsEditor>>,
    /// Settings → Workspace Profiles editor, created when that page opens.
    pub(crate) profiles: Option<Entity<crate::workspace_profiles::ProfileEditor>>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

const SETTINGS_CATEGORIES: &[(SettingsCategory, &str, &str)] = &[
    (SettingsCategory::Editor, "Editor", "settings-nav-editor"),
    (
        SettingsCategory::Appearance,
        "Appearance",
        "settings-nav-appearance",
    ),
    (
        SettingsCategory::Files,
        "Files & Folders",
        "settings-nav-files",
    ),
    (
        SettingsCategory::Shortcuts,
        "Keyboard Shortcuts",
        "settings-nav-shortcuts",
    ),
    (
        SettingsCategory::Profiles,
        "Workspace Profiles",
        "settings-nav-profiles",
    ),
    (SettingsCategory::Tasks, "Tasks", "settings-nav-tasks"),
    (
        SettingsCategory::Environments,
        "Environments",
        "settings-nav-environments",
    ),
    (SettingsCategory::Agents, "Agents", "settings-nav-agents"),
    (SettingsCategory::Skills, "Skills", "settings-nav-skills"),
    (SettingsCategory::Remote, "Remote", "settings-nav-remote"),
    (SettingsCategory::Speech, "Speech", "settings-nav-speech"),
    (
        SettingsCategory::Extensions,
        "Extensions",
        "settings-nav-extensions",
    ),
    (
        SettingsCategory::Application,
        "Application",
        "settings-nav-application",
    ),
];

/// Prepares what the page of `category` needs once it opens (editors, lazy reads).
pub(crate) fn page_opened(
    ws: &mut CresoWorkspace,
    category: SettingsCategory,
    window: &mut gpui_kit::Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    match category {
        SettingsCategory::Tasks => crate::tasks::reload_project_tasks(ws, cx),
        SettingsCategory::Profiles => {
            crate::workspace_profiles::open_settings_page(ws, window, cx);
        }
        SettingsCategory::Environments => {
            crate::environments::open_settings_page(ws, window, cx);
        }
        SettingsCategory::Files => crate::local_history::measure_usage(ws, cx),
        SettingsCategory::Remote => {
            refresh_remote_firewall(ws, false, cx);
            refresh_saved_project_folders(ws, true, cx);
        }
        SettingsCategory::Agents => {
            crate::agent_registry::SharedCliState::ensure_all_detected(cx);
            crate::agent_panel::open_api_key_settings(ws, window, cx);
            ollama::open_settings_page(ws, window, cx);
        }
        SettingsCategory::Extensions => {
            crate::extension_settings::open_settings_page(ws, window, cx);
        }
        _ => {}
    }
}

/// Prepares the sections a settings search shows (lazy reads, the API key form).
pub(crate) fn search_subscription(
    search_input: &Entity<InputState>,
    window: &gpui_kit::Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Subscription {
    cx.subscribe_in(
        search_input,
        window,
        |ws, input, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let query = input.read(cx).value();
            if !query.trim().is_empty()
                && crate::local_history::local_history_section_visible(&query)
            {
                crate::local_history::measure_usage(ws, cx);
            }
            if !query.trim().is_empty() && remote_firewall_section_visible(&query) {
                refresh_remote_firewall(ws, false, cx);
            }
            if !query.trim().is_empty() && saved_projects_section_visible(&query) {
                refresh_saved_project_folders(ws, false, cx);
            }
            if crate::agent_panel::agent_provider_cards_visible(&query) {
                crate::agent_registry::SharedCliState::ensure_all_detected(cx);
                crate::agent_panel::open_api_key_settings(ws, window, cx);
            }
            if ollama::section_visible(&query) {
                ollama::open_settings_page(ws, window, cx);
            }
            cx.notify();
        },
    )
}

type SettingsPage = (SettingsCategory, &'static str, &'static str, Div);

impl CresoWorkspace {
    /// Renders the centered Settings modal with category sidebar and search.
    pub(crate) fn render_settings_card(
        &self,
        settings: &SettingsModalState,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let query = settings.search_input.read(cx).value().trim().to_lowercase();
        let searching = !query.is_empty();

        let pages: Vec<SettingsPage> = SETTINGS_CATEGORIES
            .iter()
            .filter(|(category, _, _)| searching || *category == settings.category)
            .filter_map(|&(category, label, id)| {
                let query = if settings_query_matches(&query, &[label]) {
                    ""
                } else {
                    query.as_str()
                };
                self.render_settings_page(category, settings, query, cx)
                    .map(|page| (category, label, id, page))
            })
            .collect();
        let nav = Self::render_settings_category_nav(settings, searching, &pages, cx);
        let content = Self::render_settings_content(pages, searching, cx);
        let scroll_id = (
            "settings-modal-scroll",
            if searching {
                SETTINGS_CATEGORIES.len()
            } else {
                settings.category as usize
            },
        );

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
            .child(Self::render_settings_header(settings, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap_3()
                    .child(nav)
                    .child(
                        div()
                            .id(scroll_id)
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
                    .flex_shrink_0()
                    .text_sm()
                    .text_color(body_text)
                    .child("Settings"),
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
        settings: &SettingsModalState,
        searching: bool,
        pages: &[SettingsPage],
        cx: &Context<'_, Self>,
    ) -> impl IntoElement + use<> {
        let categories = SETTINGS_CATEGORIES.iter().filter(|(category, _, _)| {
            !searching || pages.iter().any(|(matched, ..)| matched == category)
        });
        div()
            .id("settings-category-nav")
            .flex()
            .flex_col()
            .w(rems(10.5))
            .flex_shrink_0()
            .gap_0p5()
            .pr_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll()
            .children(categories.map(|&(category, label, id)| {
                Self::render_category_nav_item(
                    category,
                    label,
                    id,
                    !searching && settings.category == category,
                    searching,
                    cx,
                )
            }))
    }

    fn render_category_nav_item(
        category: SettingsCategory,
        label: &'static str,
        id: &'static str,
        active: bool,
        match_hint: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let active_surface = theme.primary;
        let active_text = theme.primary_foreground;
        let idle_text = theme.popover_foreground;
        let hover_surface = theme.secondary_hover;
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

    fn render_settings_page(
        &self,
        category: SettingsCategory,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        match category {
            SettingsCategory::Editor => self.render_settings_editor_section(settings, query, cx),
            SettingsCategory::Appearance => self.render_settings_appearance_page(query, cx),
            SettingsCategory::Files => self.render_settings_files(settings, query, cx),
            SettingsCategory::Shortcuts => self.render_settings_shortcuts_tab(settings, query, cx),
            SettingsCategory::Profiles => {
                profiles::render_settings_profiles(self, settings, query, cx)
            }
            SettingsCategory::Tasks => tasks::render_settings_tasks(self, query, cx),
            SettingsCategory::Environments => {
                environments::render_settings_environments(self, settings, query, cx)
            }
            SettingsCategory::Agents => section::settings_page([
                self.render_settings_agents(query, cx),
                delegation::render_section(self, query, cx),
                mcp_servers::render_section(self, settings, query, cx),
            ]),
            SettingsCategory::Skills => self.render_settings_skills(settings, query, cx),
            SettingsCategory::Remote => self.render_settings_remote(settings, query, cx),
            SettingsCategory::Speech => self.render_settings_speech(query, cx),
            SettingsCategory::Extensions => {
                extensions::render_settings_extensions(self, settings, query, cx)
            }
            SettingsCategory::Application => self.render_settings_application(query, cx),
        }
    }

    fn render_settings_content(
        pages: Vec<SettingsPage>,
        searching: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let mut body = div().flex().flex_col().gap_4();
        if pages.is_empty() {
            return body.child(
                div()
                    .px_2()
                    .py_4()
                    .text_xs()
                    .text_color(muted)
                    .child("No settings match your search."),
            );
        }

        for (_, label, _, page) in pages {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .when(searching, |group| {
                        group.child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .child(label),
                        )
                    })
                    .child(page),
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
                        this.open_settings_file_from_modal(window, cx);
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
