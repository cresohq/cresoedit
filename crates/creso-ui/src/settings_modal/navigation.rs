//! Category navigation and scoped search.
use super::{SettingsCategory, SettingsModalState, SettingsPage};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, prelude::FluentBuilder as _, px, relative, rems,
};

pub(super) const SETTINGS_CATEGORIES: &[(SettingsCategory, &str, &str)] = &[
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
    (SettingsCategory::Git, "Git & GitHub", "settings-nav-git"),
    (
        SettingsCategory::Terminal,
        "Terminal",
        "settings-nav-terminal",
    ),
    (SettingsCategory::Tasks, "Tasks", "settings-nav-tasks"),
    (
        SettingsCategory::Environments,
        "Environments",
        "settings-nav-environments",
    ),
    (
        SettingsCategory::Providers,
        "Providers",
        "settings-nav-providers",
    ),
    (SettingsCategory::Agents, "Agents", "settings-nav-agents"),
    (
        SettingsCategory::Delegation,
        "Delegation",
        "settings-nav-delegation",
    ),
    (SettingsCategory::Pilot, "Creso Pilot", "settings-nav-pilot"),
    (
        SettingsCategory::McpServers,
        "MCP Servers",
        "settings-nav-mcpservers",
    ),
    (SettingsCategory::Skills, "Skills", "settings-nav-skills"),
    (SettingsCategory::Speech, "Speech", "settings-nav-speech"),
    (
        SettingsCategory::Extensions,
        "Extensions",
        "settings-nav-extensions",
    ),
    (SettingsCategory::Remote, "Remote", "settings-nav-remote"),
    (
        SettingsCategory::Application,
        "Application",
        "settings-nav-application",
    ),
];

impl SettingsCategory {
    const fn navigation(self) -> (&'static str, IconName) {
        match self {
            Self::Editor => ("General", IconName::FileCode),
            Self::Appearance => ("General", IconName::Eye),
            Self::Files => ("General", IconName::Folder),
            Self::Shortcuts => ("General", IconName::KeyRound),
            Self::Profiles => ("Workspace", IconName::PanelLeftOpen),
            Self::Git => ("Workspace", IconName::Workflow),
            Self::Terminal => ("Workspace", IconName::Terminal),
            Self::Tasks => ("Workspace", IconName::ListTodo),
            Self::Environments => ("Workspace", IconName::Settings2),
            Self::Providers => ("AI", IconName::Package),
            Self::Agents => ("AI", IconName::Bot),
            Self::Delegation => ("AI", IconName::Workflow),
            Self::Pilot => ("AI", IconName::Play),
            Self::McpServers => ("AI", IconName::Plug),
            Self::Skills => ("AI", IconName::WandSparkles),
            Self::Speech => ("AI", IconName::Mic),
            Self::Extensions => ("System", IconName::Puzzle),
            Self::Remote => ("System", IconName::Globe),
            Self::Application => ("System", IconName::Settings),
        }
    }
}

pub(super) fn render_settings_category_nav(
    settings: &SettingsModalState,
    searching: bool,
    pages: &[SettingsPage],
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let mut nav = div()
        .id("settings-category-nav")
        .flex()
        .flex_col()
        .w(rems(11.75))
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
        nav = nav.child(CresoWorkspace::render_step_button(
            "settings-all-results",
            "All results",
            cx,
            |ws, _, cx| {
                if let Some(ActiveModal::Settings(state)) = &mut ws.modal.active {
                    state.search_scope = None;
                    state.recording_shortcut = None;
                    cx.notify();
                }
            },
        ));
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
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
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
                .child(div().min_w(px(0.)).child(label))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    if filtering {
                        if let Some(ActiveModal::Settings(state)) = &mut ws.modal.active {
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
