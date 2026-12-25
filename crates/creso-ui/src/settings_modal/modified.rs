//! Compare individual preferences with the same defaults used for a new config.
//! Keep accounts, project data, secrets and installation state out of this view.
use super::SettingsModalState;
use super::section::settings_query_matches;
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use creso_core::AppConfig;
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{Context, Div, ParentElement, Styled, div, prelude::FluentBuilder as _};

pub(super) fn filter_button(
    settings: &SettingsModalState,
    cx: &Context<'_, CresoWorkspace>,
) -> Button {
    Button::new("settings-modified")
        .small()
        .label("Modified")
        .when(settings.show_modified, ButtonVariants::primary)
        .on_click(cx.listener(|ws, _, window, cx| {
            if let Some(ActiveModal::Settings(state)) = &mut ws.modal.active {
                state.show_modified = !state.show_modified;
                state.recording_shortcut = None;
                state.search_scope = None;
                if !state.show_modified {
                    let input = state.search_input.clone();
                    super::prepare_search(ws, &input, window, cx);
                }
                cx.notify();
            }
        }))
}

struct Preference {
    key: &'static str,
    title: &'static str,
    changed: fn(&AppConfig, &AppConfig) -> bool,
    describe: fn(&AppConfig) -> String,
    reset: fn(&mut AppConfig, AppConfig),
}

/// Use the persisted spelling for enum values and avoid exposing Rust debug syntax.
fn description(value: &impl serde::Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::Bool(true)) => "On".into(),
        Ok(serde_json::Value::Bool(false)) => "Off".into(),
        Ok(serde_json::Value::String(text)) if text.is_empty() => "Automatic".into(),
        Ok(serde_json::Value::String(text)) => text,
        Ok(value) => value.to_string(),
        Err(_) => "—".into(),
    }
}

macro_rules! preferences {
    ($($($field:ident).+ => $title:literal),+ $(,)?) => {
        const PREFERENCES: &[Preference] = &[$(
            Preference {
                key: stringify!($($field).+),
                title:$title,
                changed: |current, default| !PartialEq::eq(&current.$($field).+, &default.$($field).+),
                describe: |config| description(&config.$($field).+),
                reset: |config, default| config.$($field).+ = default.$($field).+,
            }
        ),+];
    };
}

preferences! {
    editor_font_family => "Editor font",
    font_size => "Editor font size",
    tab_size => "Tab size",
    indent_with_tabs => "Indentation",
    editorconfig => "EditorConfig",
    soft_wrap => "Soft wrap",
    sticky_scroll => "Sticky scroll",
    sticky_scroll_max_lines => "Sticky scroll max lines",
    show_whitespace => "Show whitespace",
    indent_guides => "Indent guides",
    format_on_save => "Format on save",
    minimap => "Minimap",
    minimap_width => "Minimap width",
    symbol_navigation => "Symbol search & Go to Definition",
    symbol_completions => "Project symbols in completions",
    outline_sidebar => "Outline in sidebar",
    bracket_pair_colors => "Bracket pair colors",
    surround_selection => "Surround selection with quotes and brackets",
    snippets => "Snippets in completion",
    suggest_language_packs => "Suggest missing language packs",
    extension_language_tools => "Extension language tools",
    extension_decorations => "Extension decorations",
    preview_tabs => "Preview tabs",
    show_tab_icons => "Tab icons",
    show_tab_close_button => "Tab close button",
    show_tab_bar_new_button => "New tab button",
    image_toolbar_position => "Preview toolbar position",
    autoplay_videos => "Autoplay videos",
    extension_editor_recovery => "Recover unsaved edits",
    theme_id => "Color scheme",
    app_icon => "App icon",
    icon_pack => "Icon pack",
    folder_icon_style => "Folder icons",
    ui_scale => "Interface zoom",
    sidebar_position => "Sidebar position",
    sidebar_width => "Sidebar width",
    sidebar_visible => "Show sidebar",
    explorer_animate_drags => "Animate file drags",
    explorer_respect_gitignore => "Respect .gitignore",
    autosave => "Autosave",
    autosave_timing => "Autosave timing",
    confirm_delete => "Confirm file deletion",
    file_display => "File labels in Git and Search",
    local_history.enabled => "Record Local History",
    local_history.keep_days => "Keep for",
    local_history.max_size_mb => "Maximum size per project",
    terminal_shell => "Terminal shell",
    terminal.font_size => "Terminal font size",
    terminal.scrollback => "Terminal scrollback",
    git.inline_blame => "Git inline blame",
    github_post_agent_reviews => "Post agent reviews to GitHub",
    agent_input_font_size => "Chat input font size",
    agent_tooltip_title_chars => "Chat tooltip length",
    agent_chat_tabs_compact => "Chat tabs",
    clock_format => "Clock format",
    agent_file_mentions => "File menu on @",
    agent_message_times => "Message times",
    agent_chat_tips => "Tips in new chats",
    agent_delegation.enabled => "Let chats delegate to other agents",
    agent_delegation.max_parallel => "Parallel subagents",
    agent_delegation.timeout_minutes => "Time limit",
    agent_delegation.wake_on_finish => "Wake the chat when a background subagent finishes",
    planned_messages_enabled => "Planned messages",
    continue_after_usage_limit => "Continue after usage limit",
    handoff_changed_files => "Tell the new agent which files were already changed",
    keep_awake => "Keep computer awake",
    auto_check_updates => "Check for updates automatically",
    auto_check_extension_updates => "Check extensions for updates automatically",
    auto_update_agent_clis => "Update agent CLIs automatically",
}

pub(super) fn search_label(query: &str) -> Option<&'static str> {
    if !query.contains(['_', '.']) {
        return None;
    }
    PREFERENCES.iter().find(|p| p.key == query).map(|p| p.title)
}

pub(super) fn render_modified_settings(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let defaults = AppConfig::default();
    let mut rows = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_sm().child("Modified preferences"));
    let mut found = false;
    for pref in PREFERENCES {
        if !(pref.changed)(&ws.config, &defaults)
            || !settings_query_matches(query, &[pref.key, pref.title])
        {
            continue;
        }
        found = true;
        let info = format!(
            "{}  ·  {} → {} (default)",
            pref.key,
            (pref.describe)(&ws.config),
            (pref.describe)(&defaults)
        );
        rows = rows.child(
            ws.render_setting_row(
                pref.title,
                info,
                Button::new(pref.key)
                    .small()
                    .label("Reset")
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        let mut next = ws.config.clone();
                        (pref.reset)(&mut next, AppConfig::default());
                        ws.apply_config_live(next, window, cx);
                        ws.apply_window_ui_scale(window, cx);
                        cx.notify();
                    })),
                cx,
            ),
        );
    }
    rows.when(!found, |rows| {
        rows.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("No matching modified preferences."),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resetting_one_field_preserves_other_changes() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(description(&true), "On");
        assert_eq!(description(&String::new()), "Automatic");
        let defaults = AppConfig::default();
        let mut config = AppConfig {
            soft_wrap: !defaults.soft_wrap,
            ..AppConfig::default()
        };
        config.terminal.font_size = 18.;
        let pref = PREFERENCES
            .iter()
            .find(|p| p.key == "terminal.font_size")
            .ok_or("missing terminal preference")?;
        assert!((pref.changed)(&config, &defaults));
        (pref.reset)(&mut config, AppConfig::default());
        assert!(!(pref.changed)(&config, &defaults));
        assert_ne!(config.soft_wrap, defaults.soft_wrap);
        assert_eq!(search_label("show_tab_icons"), Some("Tab icons"));
        Ok(())
    }
}
