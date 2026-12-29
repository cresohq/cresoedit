//! Native GPUI Settings modal opened from the macOS menu bar (`CresoEdit → Settings…`, `⌘,`).

mod agent_picker;
mod agent_setup;
mod agents;
mod ai_workspace;
mod appearance;
mod application;
mod chat_tips;
pub(crate) use chat_tips::set_chat_tips;
mod controls;
mod custom_servers;
mod delegation;
mod editor;
mod environments;
mod extensions;
mod files;
mod font;
mod git;
pub(crate) mod global_instructions;
mod handoff_files;
mod icons;
mod keybindings;
pub(crate) use keybindings::ShortcutLookup;
mod language_tools;
mod languages;
mod manage_page;
mod mcp_servers;
mod message_times;
mod modified;
mod navigation;
mod terminal;
use navigation::SETTINGS_CATEGORIES;
mod ollama;
mod pilot;
pub(crate) use custom_servers::{
    CustomServerSettings, render_section as render_custom_servers_section,
};
pub(crate) use ollama::render_section as render_ollama_section;
mod profiles;
mod remote;
mod remote_projects;
mod routines;
mod sidebar;
mod skills;
mod speech;
mod tasks;
mod updates;

use creso_kit::component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
};
use creso_kit::{
    AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, Subscription, div,
    prelude::FluentBuilder as _, px, relative, rems,
};
use creso_ui_agents::editor::AppChats as _;
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
pub(crate) use creso_ui_shared::settings_section as section;
pub(crate) use mcp_servers::McpServerSettings;
pub(crate) use remote::{
    RemoteFirewallState, refresh_remote_firewall, remote_firewall_section_visible,
};
pub(crate) use remote_projects::SavedProjectFolders;
use remote_projects::{refresh_saved_project_folders, saved_projects_section_visible};
use section::settings_query_matches;
pub(crate) use skills::SkillSettings;
pub(crate) use speech::{live_voice_row, read_aloud_row};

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
    Git,
    Terminal,
    Providers,
    McpServers,
    Agents,
    Delegation,
    Pilot,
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
    pub(crate) speech_vocabulary_input: Entity<InputState>,
    pub(crate) remote_port_input: Entity<InputState>,
    pub(crate) remote_public_url_input: Entity<InputState>,
    pub(crate) providers: creso_ui_chat::ProviderSettings,
    /// Settings → Providers Ollama host field and model status, created when that page opens.
    pub(crate) ollama_form: Option<ollama::OllamaForm>,
    /// Settings → Providers custom servers: their status and the editor.
    pub(crate) custom_servers: CustomServerSettings,
    pub(crate) skills: SkillSettings,
    /// Settings → MCP Servers editor.
    pub(crate) mcp_servers: McpServerSettings,
    /// Created only while editing a custom delegation role.
    pub(crate) role_editor: Option<delegation::RoleEditor>,
    pub(crate) shortcut_lookup: ShortcutLookup,
    pub(crate) search_scope: Option<SettingsCategory>,
    pub(crate) show_icon_choices: bool,
    pub(crate) show_modified: bool,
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
    /// Settings → Creso Pilot editor, created when that page opens.
    pub(crate) pilot: Option<Entity<crate::pilot::PilotSettingsEditor>>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

/// Prepares what the page of `category` needs once it opens (editors, lazy reads).
pub(crate) fn page_opened(
    ws: &mut CresoWorkspace,
    category: SettingsCategory,
    window: &mut creso_kit::Window,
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
        SettingsCategory::Pilot => crate::pilot::open_settings_page(ws, window, cx),
        SettingsCategory::Files => crate::local_history::measure_usage(ws, cx),
        SettingsCategory::Delegation => {
            crate::agent_registry::SharedCliState::ensure_detected(&mut cx.chats());
        }
        SettingsCategory::Remote => {
            refresh_remote_firewall(ws, false, cx);
            refresh_saved_project_folders(ws, true, cx);
        }
        SettingsCategory::Providers => {
            crate::agent_registry::SharedCliState::ensure_all_detected(&mut cx.chats());
            ollama::open_settings_page(ws, window, cx);
            custom_servers::open_settings_page(ws, cx);
        }
        SettingsCategory::Extensions => {
            crate::extension_settings::open_settings_page(ws, window, cx);
        }
        _ => {}
    }
}

/// The search field, which prepares the sections a search shows (lazy reads, the API key form).
pub(crate) fn search_input(
    window: &mut creso_kit::Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> (Entity<InputState>, Subscription) {
    let search_input = cx.new(|cx| {
        InputState::new(window, cx).localized_placeholder(
            || tr!("workspace.preferences.search_settings"),
            window,
            cx,
        )
    });
    let subscription = cx.subscribe_in(
        &search_input,
        window,
        |ws, input, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            if let Some(state) = ws.modal.settings_mut() {
                state.search_scope = None;
                if state.show_modified {
                    cx.notify();
                    return;
                }
            }
            prepare_search(ws, input, window, cx);
            cx.notify();
        },
    );
    (search_input, subscription)
}

fn prepare_search(
    ws: &mut CresoWorkspace,
    input: &Entity<InputState>,
    window: &mut creso_kit::Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let query = input.read(cx).value();
    if query.trim().is_empty() {
        return;
    }
    if crate::local_history::local_history_section_visible(&query) {
        crate::local_history::measure_usage(ws, cx);
    }
    if remote_firewall_section_visible(&query) {
        refresh_remote_firewall(ws, false, cx);
    }
    if saved_projects_section_visible(&query) {
        refresh_saved_project_folders(ws, false, cx);
    }
    if creso_ui_chat::agent_provider_cards_visible(&query) {
        crate::agent_registry::SharedCliState::ensure_all_detected(&mut cx.chats());
    }
    if creso_ui_chat::codex_accounts_visible(&query) {
        creso_chats::reset_credits::ResetCreditStore::refresh_stale(&mut cx.chats());
    }
    if creso_ui_chat::claude_settings_visible(&query) {
        ws.with_chat(cx, |chat, cx| {
            creso_ui_chat::open_api_key_settings(chat, window, cx);
        });
    }
    if ollama::section_visible(&query) {
        ollama::open_settings_page(ws, window, cx);
    }
    if custom_servers::section_visible(&query) {
        custom_servers::open_settings_page(ws, cx);
    }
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
        let query = if settings.shortcut_lookup.active() {
            String::new()
        } else {
            settings.search_input.read(cx).value().trim().to_lowercase()
        };
        let searching = !query.is_empty();

        let mut pages: Vec<SettingsPage> = SETTINGS_CATEGORIES
            .iter()
            .filter(|(category, _, _)| {
                !settings.show_modified && (searching || *category == settings.category)
            })
            .filter_map(|&(category, label, id)| {
                let label = label.text();
                let query = if settings_query_matches(&query, &[label]) {
                    ""
                } else {
                    query.as_str()
                };
                self.render_settings_page(category, settings, query, cx)
                    .map(|page| (category, label, id, page))
            })
            .collect();
        let nav = navigation::render_settings_category_nav(settings, searching, &pages, cx);
        if searching && let Some(scope) = settings.search_scope {
            pages.retain(|(category, ..)| *category == scope);
        }
        let content = if settings.show_modified {
            modified::render_modified_settings(self, &query, cx)
        } else {
            Self::render_settings_content(pages, searching, cx)
        };
        let scroll_id = (
            "settings-modal-scroll",
            if settings.show_modified {
                SETTINGS_CATEGORIES.len() + 1
            } else if searching && settings.search_scope.is_none() {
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
            .w(rems(60.0))
            .max_w(relative(0.94))
            .h(rems(46.0))
            .max_h(relative(0.92))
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
                    .w(navigation::NAV_WIDTH)
                    .max_w(relative(0.4))
                    .text_sm()
                    .text_color(body_text)
                    .child(tr!("settings.settings_modal.settings")),
            )
            .when(!settings.shortcut_lookup.active(), |header| {
                header.child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(Input::new(&settings.search_input)),
                )
            })
            .when(
                settings.category == SettingsCategory::Shortcuts && !settings.show_modified,
                |header| header.child(keybindings::lookup_controls(settings, cx)),
            )
            .when(!settings.shortcut_lookup.active(), |header| {
                header.child(modified::filter_button(settings, cx))
            })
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

    fn render_settings_page(
        &self,
        category: SettingsCategory,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        match category {
            SettingsCategory::Editor => self.render_settings_editor_section(settings, query, cx),
            SettingsCategory::Appearance => {
                self.render_settings_appearance_page(settings, query, cx)
            }
            SettingsCategory::Files => self.render_settings_files(settings, query, cx),
            SettingsCategory::Shortcuts => self.render_settings_shortcuts_tab(settings, query, cx),
            SettingsCategory::Profiles => {
                profiles::render_settings_profiles(self, settings, query, cx)
            }
            SettingsCategory::Tasks => tasks::render_settings_tasks(self, query, cx),
            SettingsCategory::Environments => {
                environments::render_settings_environments(self, settings, query, cx)
            }
            SettingsCategory::Providers => {
                let cx_chat = self.chat_render_cx(cx);
                section::settings_page([
                    self.chat().render_settings_providers(
                        query,
                        |label| self.render_codex_network_setting_row(label, cx),
                        &cx_chat,
                    ),
                    render_ollama_section(self, query, cx),
                    render_custom_servers_section(self, query, cx),
                ])
            }
            SettingsCategory::Terminal => terminal::render_settings_terminal(self, query, cx),
            SettingsCategory::Git => git::render_settings_git(self, query, cx),
            SettingsCategory::Agents => section::settings_page([
                self.render_agent_preferences(query, cx),
                global_instructions::render_section(self, query, cx),
                agent_setup::render_section(self, query, cx),
            ]),
            SettingsCategory::Delegation => delegation::render_page(self, settings, query, cx),
            SettingsCategory::Pilot => pilot::render_settings_pilot(self, settings, query, cx),
            SettingsCategory::McpServers => section::settings_page([
                self.render_builtin_mcp(query, cx),
                mcp_servers::render_section(self, settings, query, cx),
            ]),
            SettingsCategory::Skills => self.render_settings_skills(settings, query, cx),
            SettingsCategory::Remote => self.render_settings_remote(settings, query, cx),
            SettingsCategory::Speech => self.render_settings_speech(settings, query, cx),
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
                    .child(tr!("settings.settings_modal.no_settings_match_your_search")),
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

        let open = div()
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
            .child(tr!("settings.settings_modal.open_config_toml_in_editor"));
        let done = div()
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
            .child(tr!("settings.settings_modal.done_esc"));
        controls::settings_footer_layout(open, done)
            .flex_shrink_0()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
    }
}
