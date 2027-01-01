//! Category navigation and scoped search.
use super::{SettingsCategory, SettingsModalState, SettingsPage};
use crate::workspace::CresoWorkspace;
use creso_kit::assets::IconName;
use creso_kit::component::{ActiveTheme, Icon, Sizable as _};
use creso_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Rems, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px, relative, rems,
};
use creso_ui_shared::count_badge::count_badge;

pub(super) const SETTINGS_CATEGORIES: &[(SettingsCategory, creso_i18n::Key, &str)] = &[
    (
        SettingsCategory::Editor,
        tr_key!("settings.navigation.editor"),
        "settings-nav-editor",
    ),
    (
        SettingsCategory::Appearance,
        tr_key!("settings.navigation.appearance"),
        "settings-nav-appearance",
    ),
    (
        SettingsCategory::Files,
        tr_key!("settings.navigation.files_folders"),
        "settings-nav-files",
    ),
    (
        SettingsCategory::Shortcuts,
        tr_key!("settings.navigation.keyboard_shortcuts"),
        "settings-nav-shortcuts",
    ),
    (
        SettingsCategory::Profiles,
        tr_key!("settings.shared.workspace_profiles"),
        "settings-nav-profiles",
    ),
    (
        SettingsCategory::Git,
        tr_key!("settings.navigation.git_github"),
        "settings-nav-git",
    ),
    (
        SettingsCategory::Terminal,
        tr_key!("settings.navigation.terminal"),
        "settings-nav-terminal",
    ),
    (
        SettingsCategory::Tasks,
        tr_key!("settings.navigation.tasks"),
        "settings-nav-tasks",
    ),
    (
        SettingsCategory::Environments,
        tr_key!("settings.shared.environments"),
        "settings-nav-environments",
    ),
    (
        SettingsCategory::Providers,
        tr_key!("settings.shared.providers"),
        "settings-nav-providers",
    ),
    (
        SettingsCategory::Agents,
        tr_key!("settings.shared.agents"),
        "settings-nav-agents",
    ),
    (
        SettingsCategory::Delegation,
        tr_key!("settings.navigation.delegation"),
        "settings-nav-delegation",
    ),
    (
        SettingsCategory::Pilot,
        tr_key!("settings.navigation.creso_pilot"),
        "settings-nav-pilot",
    ),
    (
        SettingsCategory::McpServers,
        tr_key!("settings.navigation.mcp_servers"),
        "settings-nav-mcpservers",
    ),
    (
        SettingsCategory::Skills,
        tr_key!("settings.navigation.skills"),
        "settings-nav-skills",
    ),
    (
        SettingsCategory::Speech,
        tr_key!("settings.navigation.speech"),
        "settings-nav-speech",
    ),
    (
        SettingsCategory::Extensions,
        tr_key!("settings.navigation.extensions"),
        "settings-nav-extensions",
    ),
    (
        SettingsCategory::Languages,
        tr_key!("settings.languages.languages"),
        "settings-nav-languages",
    ),
    (
        SettingsCategory::Remote,
        tr_key!("settings.shared.remote"),
        "settings-nav-remote",
    ),
    (
        SettingsCategory::Application,
        tr_key!("settings.navigation.application"),
        "settings-nav-application",
    ),
];

impl SettingsCategory {
    fn navigation(self) -> (&'static str, IconName) {
        match self {
            Self::Editor => (tr!("settings.shared.general"), IconName::FileCode),
            Self::Appearance => (tr!("settings.shared.general"), IconName::Eye),
            Self::Files => (tr!("settings.shared.general"), IconName::Folder),
            Self::Shortcuts => (tr!("settings.shared.general"), IconName::KeyRound),
            Self::Profiles => (
                tr!("settings.navigation.workspace"),
                IconName::PanelLeftOpen,
            ),
            Self::Git => (tr!("settings.navigation.workspace"), IconName::Workflow),
            Self::Terminal => (tr!("settings.navigation.workspace"), IconName::Terminal),
            Self::Tasks => (tr!("settings.navigation.workspace"), IconName::ListTodo),
            Self::Environments => (tr!("settings.navigation.workspace"), IconName::Settings2),
            Self::Providers => (tr!("settings.navigation.ai"), IconName::Package),
            Self::Agents => (tr!("settings.navigation.ai"), IconName::Bot),
            Self::Delegation => (tr!("settings.navigation.ai"), IconName::Workflow),
            Self::Pilot => (tr!("settings.navigation.ai"), IconName::Play),
            Self::McpServers => (tr!("settings.navigation.ai"), IconName::Plug),
            Self::Skills => (tr!("settings.navigation.ai"), IconName::WandSparkles),
            Self::Speech => (tr!("settings.navigation.ai"), IconName::Mic),
            Self::Extensions => (tr!("settings.shared.system"), IconName::Puzzle),
            Self::Languages => (tr!("settings.shared.system"), IconName::FileCode),
            Self::Remote => (tr!("settings.shared.system"), IconName::Globe),
            Self::Application => (tr!("settings.shared.system"), IconName::Settings),
        }
    }
}

/// Width of the sidebar and of the title above it, so the search field lines up with the settings.
pub(super) const NAV_WIDTH: Rems = rems(11.75);

pub(super) fn render_settings_category_nav(
    settings: &SettingsModalState,
    searching: bool,
    pages: &[SettingsPage],
    extension_updates: usize,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let mut nav = div()
        .id("settings-category-nav")
        .flex()
        .flex_col()
        .w(NAV_WIDTH)
        // Leaves the page most of a small window at a large interface scale.
        .max_w(relative(0.4))
        .flex_shrink_0()
        .gap_0p5()
        .pr_2()
        .border_r_1()
        .border_color(theme.border)
        .overflow_y_scroll();
    let filtering = searching && !settings.show_modified;
    if filtering {
        nav = nav.child(
            CresoWorkspace::render_step_button(
                "settings-all-results",
                tr!("settings.navigation.all_results"),
                cx,
                |ws, _, cx| {
                    if let Some(state) = ws.modal.settings_mut() {
                        state.search_scope = None;
                        state.recording_shortcut = None;
                        cx.notify();
                    }
                },
            )
            .flex_shrink_0()
            .truncate(),
        );
    }
    let mut last_group = "";
    for &(category, label, id) in SETTINGS_CATEGORIES {
        if filtering && !pages.iter().any(|(page, ..)| *page == category) {
            continue;
        }
        let (group, icon) = category.navigation();
        if last_group != group {
            nav = nav.child(
                div()
                    .flex_shrink_0()
                    .when(!last_group.is_empty(), Styled::mt_1)
                    .px_2()
                    .py_0p5()
                    .text_xs()
                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(group),
            );
            last_group = group;
        }
        let active = if filtering {
            settings.search_scope == Some(category)
        } else {
            !settings.show_modified && settings.category == category
        };
        let hover = theme.secondary_hover;
        nav = nav.child(
            div()
                .id(id)
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_xs()
                .when(active, |row| {
                    row.bg(theme.primary).text_color(theme.primary_foreground)
                })
                .when(!active, |row| row.hover(move |s| s.bg(hover)))
                .child(Icon::new(icon).xsmall())
                .child(div().flex_1().min_w(px(0.)).truncate().child(label.text()))
                .when(
                    category == SettingsCategory::Extensions && extension_updates > 0,
                    |row| row.child(count_badge(extension_updates, cx)),
                )
                .on_click(cx.listener(move |ws, _, window, cx| {
                    if filtering {
                        if let Some(state) = ws.modal.settings_mut() {
                            state.search_scope = Some(category);
                            state.category = category;
                            state.recording_shortcut = None;
                        }
                        super::page_opened(ws, category, window, cx);
                        cx.notify();
                    } else {
                        ws.set_settings_category(category, window, cx);
                    }
                })),
        );
    }
    nav
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_has_unique_ids_and_contiguous_groups() {
        let mut ids = std::collections::BTreeSet::new();
        let mut groups = Vec::new();
        for &(category, _, id) in SETTINGS_CATEGORIES {
            assert!(ids.insert(id));
            groups.push(category.navigation().0);
        }
        groups.dedup();
        assert_eq!(groups, ["General", "Workspace", "AI", "System"]);
    }
}
