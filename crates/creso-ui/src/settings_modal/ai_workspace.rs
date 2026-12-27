//! Settings → Agents → AI workspace: which areas are on, and how the chat is laid out there.

use creso_core::ai_workspace::{AiWorkspaceSettings, ChatWidth};
use gpui_kit::component::{ActiveTheme, Sizable, switch::Switch};
use gpui_kit::{Context, Div, ParentElement, Styled};

use super::controls::button_group;
use super::routines;
use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;

/// One on/off setting of the section.
struct Toggle {
    id: &'static str,
    label: creso_i18n::Key,
    info: creso_i18n::Key,
    keywords: &'static [&'static str],
    value: fn(&mut AiWorkspaceSettings) -> &mut bool,
}

const CHAT_TABS: Toggle = Toggle {
    id: "settings-ai-workspace-tabs",
    label: tr_key!("settings.ai_workspace.chat_tabs"),
    info: tr_key!("settings.ai_workspace.chat_tabs_info"),
    keywords: &["tabs", "sidebar", "collapsed", "scroll", "fullscreen"],
    value: |areas| &mut areas.chat_tabs,
};

const AREAS: [Toggle; 3] = [
    Toggle {
        id: "settings-ai-workspace-prs",
        label: tr_key!("settings.ai_workspace.pull_requests"),
        info: tr_key!("settings.ai_workspace.pull_requests_info"),
        keywords: &["github", "pr", "review", "hide"],
        value: |areas| &mut areas.pull_requests,
    },
    Toggle {
        id: "settings-ai-workspace-actions",
        label: tr_key!("settings.ai_workspace.actions"),
        info: tr_key!("settings.ai_workspace.actions_info"),
        keywords: &["github", "ci", "workflow", "runs", "hide"],
        value: |areas| &mut areas.actions,
    },
    Toggle {
        id: "settings-ai-workspace-pilot",
        label: tr_key!("settings.ai_workspace.pilot"),
        info: tr_key!("settings.ai_workspace.pilot_info"),
        keywords: &["pilot", "issues", "queue", "autonomous", "hide"],
        value: |areas| &mut areas.pilot,
    },
];

/// The section (a free function so `CresoWorkspace` gains no `impl` file).
pub(super) fn render_section(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let mut section = SettingsSection::new(
        tr_key!("settings.ai_workspace.title"),
        query,
        &["preferences", "fullscreen"],
    );
    for area in &AREAS {
        section.row(area.label, area.keywords, |label| {
            render_toggle(ws, area, label, cx)
        });
    }
    section.row(
        tr_key!("settings.shared.routines"),
        &["schedule", "recurring", "repeat", "cron", "daily"],
        |label| routines::render_routines_setting_row(ws, label, cx),
    );
    section.row(
        tr_key!("settings.ai_workspace.chat_width"),
        &["column", "narrow", "wide", "line length", "fullscreen"],
        |label| render_chat_width(ws, label, cx),
    );
    section.row(CHAT_TABS.label, CHAT_TABS.keywords, |label| {
        render_toggle(ws, &CHAT_TABS, label, cx)
    });
    section.finish(cx.theme().muted_foreground)
}

fn render_toggle(
    ws: &CresoWorkspace,
    toggle: &Toggle,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let value = toggle.value;
    let mut settings = ws.config.ai_workspace;
    let switch = Switch::new(toggle.id)
        .small()
        .checked(*value(&mut settings))
        .accessibility_label(String::from(label))
        .on_change(cx.listener(move |ws, enabled: &bool, _, cx| {
            change(ws, |settings| *value(settings) = *enabled, cx);
        }));
    ws.render_setting_row(label, toggle.info.text(), switch, cx)
}

fn render_chat_width(
    ws: &CresoWorkspace,
    label: &'static str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let current = ws.config.ai_workspace.chat_width;
    let choices = [
        (
            ChatWidth::Narrow,
            "settings-chat-width-narrow",
            tr!("settings.ai_workspace.narrow"),
        ),
        (
            ChatWidth::Normal,
            "settings-chat-width-normal",
            tr!("settings.ai_workspace.normal"),
        ),
        (
            ChatWidth::Wide,
            "settings-chat-width-wide",
            tr!("settings.ai_workspace.wide"),
        ),
        (
            ChatWidth::Full,
            "settings-chat-width-full",
            tr!("settings.ai_workspace.full"),
        ),
    ]
    .into_iter()
    .fold(button_group().flex_wrap(), |row, (width, id, label)| {
        row.child(CresoWorkspace::render_pill_choice(
            id,
            label,
            current == width,
            cx,
            move |ws, _, cx| change(ws, |settings| settings.chat_width = width, cx),
        ))
    });
    ws.render_setting_row(
        label,
        tr!("settings.ai_workspace.chat_width_info"),
        choices,
        cx,
    )
}

/// Applies `edit` to the settings, for the whole app and every window, when it changes them.
fn change(
    ws: &mut CresoWorkspace,
    edit: impl FnOnce(&mut AiWorkspaceSettings),
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let mut next = ws.config.ai_workspace;
    edit(&mut next);
    if next == ws.config.ai_workspace {
        return;
    }
    ws.config.ai_workspace = next;
    ws.persist_config_async(cx);
    cx.notify();
}
