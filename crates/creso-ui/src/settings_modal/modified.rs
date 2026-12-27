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
        .label(tr!("settings.modified.modified"))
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
    title: creso_i18n::Key,
    changed: fn(&AppConfig, &AppConfig) -> bool,
    describe: fn(&AppConfig) -> String,
    reset: fn(&mut AppConfig, AppConfig),
}

/// Use the persisted spelling for enum values and avoid exposing Rust debug syntax.
fn description(value: &impl serde::Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::Bool(true)) => tr!("settings.modified.on").into(),
        Ok(serde_json::Value::Bool(false)) => tr!("settings.shared.off").into(),
        Ok(serde_json::Value::String(text)) if text.is_empty() => {
            tr!("settings.modified.automatic").into()
        }
        Ok(serde_json::Value::String(text)) => text,
        Ok(value) => value.to_string(),
        Err(_) => "—".into(),
    }
}

macro_rules! preferences {
    ($($($field:ident).+ => $title:expr),+ $(,)?) => {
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
    editor_font_family => tr_key!("settings.shared.editor_font"),
    font_size => tr_key!("settings.shared.editor_font_size"),
    tab_size => tr_key!("settings.shared.tab_size"),
    indent_with_tabs => tr_key!("settings.shared.indentation"),
    editorconfig => tr_key!("settings.shared.editorconfig"),
    soft_wrap => tr_key!("settings.shared.soft_wrap"),
    sticky_scroll => tr_key!("settings.shared.sticky_scroll"),
    sticky_scroll_max_lines => tr_key!("settings.shared.sticky_scroll_max_lines"),
    show_whitespace => tr_key!("settings.shared.show_whitespace"),
    indent_guides => tr_key!("settings.shared.indent_guides"),
    format_on_save => tr_key!("settings.shared.format_on_save"),
    minimap => tr_key!("settings.shared.minimap"),
    minimap_width => tr_key!("settings.shared.minimap_width"),
    symbol_navigation => tr_key!("settings.shared.symbol_search_go_to_definition"),
    symbol_completions => tr_key!("settings.shared.project_symbols_in_completions"),
    outline_sidebar => tr_key!("settings.shared.outline_in_sidebar"),
    bracket_pair_colors => tr_key!("settings.shared.bracket_pair_colors"),
    surround_selection => tr_key!("settings.shared.surround_selection_with_quotes_and"),
    snippets => tr_key!("settings.shared.snippets_in_completion"),
    suggest_language_packs => tr_key!("settings.shared.suggest_missing_language_packs"),
    extension_language_tools => tr_key!("settings.shared.extension_language_tools"),
    extension_decorations => tr_key!("settings.shared.extension_decorations"),
    preview_tabs => tr_key!("settings.shared.preview_tabs"),
    show_tab_icons => tr_key!("settings.shared.tab_icons"),
    show_tab_close_button => tr_key!("settings.shared.tab_close_button"),
    show_tab_bar_new_button => tr_key!("settings.shared.new_tab_button"),
    image_toolbar_position => tr_key!("settings.shared.preview_toolbar_position"),
    autoplay_videos => tr_key!("settings.shared.autoplay_videos"),
    extension_editor_recovery => tr_key!("settings.shared.recover_unsaved_edits"),
    theme_id => tr_key!("settings.shared.color_scheme"),
    app_icon => tr_key!("settings.shared.app_icon"),
    icon_pack => tr_key!("settings.shared.icon_pack"),
    folder_icon_style => tr_key!("settings.shared.folder_icons"),
    ui_scale => tr_key!("settings.shared.interface_zoom"),
    sidebar_position => tr_key!("settings.shared.sidebar_position"),
    sidebar_width => tr_key!("settings.shared.sidebar_width"),
    sidebar_visible => tr_key!("settings.shared.show_sidebar"),
    explorer_animate_drags => tr_key!("settings.shared.animate_file_drags"),
    explorer_respect_gitignore => tr_key!("settings.modified.respect_gitignore"),
    autosave => tr_key!("settings.shared.autosave"),
    autosave_timing => tr_key!("settings.shared.autosave_timing"),
    confirm_delete => tr_key!("settings.shared.confirm_file_deletion"),
    file_display => tr_key!("settings.shared.file_labels_in_git_and_search"),
    local_history.enabled => tr_key!("local_history.settings.record_local_history"),
    local_history.keep_days => tr_key!("local_history.settings.keep_for"),
    local_history.max_size_mb => tr_key!("local_history.settings.maximum_size_per_project"),
    terminal_shell => tr_key!("settings.modified.terminal_shell"),
    terminal.font_size => tr_key!("settings.shared.terminal_font_size"),
    terminal.scrollback => tr_key!("settings.modified.terminal_scrollback"),
    git.inline_blame => tr_key!("settings.shared.git_inline_blame"),
    github_post_agent_reviews => tr_key!("settings.shared.post_agent_reviews_to_github"),
    agent_input_font_size => tr_key!("settings.shared.chat_input_font_size"),
    agent_tooltip_title_chars => tr_key!("settings.shared.chat_tooltip_length"),
    agent_chat_tabs_compact => tr_key!("settings.shared.chat_tabs"),
    ai_workspace.chat_width => tr_key!("settings.ai_workspace.chat_width"),
    ai_workspace.chat_tabs => tr_key!("settings.ai_workspace.chat_tabs"),
    ai_workspace.pull_requests => tr_key!("settings.ai_workspace.pull_requests"),
    ai_workspace.actions => tr_key!("settings.ai_workspace.actions"),
    ai_workspace.pilot => tr_key!("settings.ai_workspace.pilot"),
    routines_enabled => tr_key!("settings.shared.routines"),
    clock_format => tr_key!("settings.shared.clock_format"),
    agent_file_mentions => tr_key!("settings.shared.file_menu_on"),
    agent_message_times => tr_key!("settings.shared.message_times"),
    read_aloud => tr_key!("settings.shared.read_replies_aloud"),
    voice_speed => tr_key!("settings.shared.speaking_speed"),
    agent_chat_tips => tr_key!("settings.shared.tips_in_new_chats"),
    agent_delegation.enabled => tr_key!("settings.shared.let_chats_delegate_to_other_agents"),
    agent_delegation.max_parallel => tr_key!("settings.shared.parallel_subagents"),
    agent_delegation.timeout_minutes => tr_key!("settings.shared.time_limit"),
    agent_delegation.wake_on_finish => tr_key!("settings.shared.wake_the_chat_when_a_background"),
    planned_messages_enabled => tr_key!("settings.shared.planned_messages"),
    continue_after_usage_limit => tr_key!("settings.shared.continue_after_usage_limit"),
    handoff_changed_files => tr_key!("settings.shared.tell_the_new_agent_which_files"),
    language => tr_key!("settings.shared.interface_language"),
    keep_awake => tr_key!("settings.shared.keep_computer_awake"),
    auto_check_updates => tr_key!("settings.shared.check_for_updates_automatically"),
    auto_check_extension_updates => tr_key!("settings.shared.check_extensions_for_updates"),
    auto_update_agent_clis => tr_key!("settings.shared.update_agent_clis_automatically"),
}

pub(super) fn search_label(query: &str) -> Option<&'static str> {
    if !query.contains(['_', '.']) {
        return None;
    }
    PREFERENCES
        .iter()
        .find(|p| p.key == query)
        .map(|p| p.title.text())
}

pub(super) fn render_modified_settings(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let defaults = AppConfig::default();
    let mut rows = div().flex().flex_col().gap_2().child(
        div()
            .text_sm()
            .child(tr!("settings.modified.modified_preferences")),
    );
    let mut found = false;
    for pref in PREFERENCES {
        if !(pref.changed)(&ws.config, &defaults)
            || !settings_query_matches(query, &[pref.key, pref.title.text(), pref.title.english()])
        {
            continue;
        }
        found = true;
        let info = tr!(
            "settings.modified.default",
            key = pref.key,
            config = (pref.describe)(&ws.config),
            defaults = (pref.describe)(&defaults)
        );
        rows = rows.child(
            ws.render_setting_row(
                pref.title.text(),
                info,
                Button::new(pref.key)
                    .small()
                    .label(tr!("common.reset"))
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
                .child(tr!("settings.modified.no_matching_modified_preferences")),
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
