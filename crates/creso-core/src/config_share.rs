//! Annotated `config.toml` rendering: shareable preferences vs. local-only data.
//!
//! CresoEdit keeps a single `config.toml`. On save, comments mark which keys are safe to
//! copy/publish and which hold identities, absolute paths, or window layout.
//!
//! Nested share preferences are written as inline tables so the `# share` block stays
//! contiguous. TOML forbids bare keys after a `[table]` header; without inlining, share
//! tables would force don't-share roots into the wrong section.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Serialize;
use toml::Value;

use crate::{
    ClockFormat, CoreError, FileDisplay, FindMode, GitProfile, GitSettings, ImageToolbarPosition,
    KeymapPreset, LocalHistorySettings, LogLevel, RemoteAccessConfig, ShortcutStyle,
    SidebarPosition, StatusBarItems, WorkspaceGitPanelState,
    app_icon::AppIconChoice,
    config::{AppConfig, SCHEMA_VERSION, split_keybindings_for_saving},
    formatter::LocalFormatterChoices,
    icon_pack::FolderIconStyle,
    prompt_skills::PromptSkills,
};

/// Comment banner written above shareable preference keys.
pub(crate) const SHARE_BANNER: &str = "# share — safe to copy or publish";

/// Comment banner written above identities, machine paths, and window layout.
pub(crate) const DONT_SHARE_BANNER: &str =
    "# don't share — identities, machine paths, and window layout";

/// Preference keys that are safe to copy between machines or publish.
#[derive(Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Mirrors the independent boolean preference keys already stored in AppConfig"
)]
struct ShareableConfig<'a> {
    schema_version: u32,
    theme_id: &'a str,
    last_dark_theme: &'a str,
    last_light_theme: &'a str,
    editor_font_family: &'a str,
    icon_pack: &'a str,
    folder_icon_style: FolderIconStyle,
    app_icon: &'a AppIconChoice,
    font_size: f32,
    tab_size: usize,
    indent_with_tabs: bool,
    soft_wrap: bool,
    soft_wrap_extensions: &'a [String],
    show_whitespace: bool,
    indent_guides: bool,
    color_picker_extensions: &'a [String],
    minimap: bool,
    minimap_width: f32,
    symbol_navigation: bool,
    symbol_completions: bool,
    bracket_pair_colors: bool,
    extension_language_tools: bool,
    extension_decorations: bool,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    extension_decorations_hidden: &'a BTreeSet<String>,
    surround_selection: bool,
    sticky_scroll: bool,
    sticky_scroll_max_lines: usize,
    outline_sidebar: bool,
    editorconfig: bool,
    snippets: bool,
    confirm_delete: bool,
    explorer_respect_gitignore: bool,
    explorer_animate_drags: bool,
    todo_markers: &'a [String],
    #[serde(skip_serializing_if = "KeymapPreset::is_default")]
    keymap_preset: KeymapPreset,
    /// First key per action; older versions read only this (see `config::keybindings`).
    keybindings: BTreeMap<&'a str, &'a str>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    extra_keybindings: BTreeMap<&'a str, &'a [String]>,
    find_mode: FindMode,
    autosave: bool,
    autosave_timing: crate::AutosaveTiming,
    format_on_save: bool,
    formatter_prompts_dismissed: &'a [String],
    suggest_language_packs: bool,
    language_prompts_dismissed: &'a [String],
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    formatters: &'a BTreeMap<String, String>,
    agent_input_font_size: f32,
    terminal: crate::config::TerminalSettings,
    planned_messages_enabled: bool,
    continue_after_usage_limit: bool,
    handoff_changed_files: bool,
    import_chats_on_add: bool,
    agent_lower_priority: bool,
    notify_agent_questions: bool,
    confirm_quit_with_agents: bool,
    routines_enabled: bool,
    cresoedit_mcp_server: bool,
    agent_setup_changes: bool,
    agent_setup_mcp_servers: bool,
    agent_file_mentions: bool,
    agent_prompt_suggestions: bool,
    agent_message_times: bool,
    agent_chat_tips: bool,
    github_post_agent_reviews: bool,
    ai_workspace: crate::ai_workspace::AiWorkspaceSettings,
    agent_fullscreen_split: bool,
    agent_chat_tabs_compact: bool,
    agent_tooltip_title_chars: usize,
    clock_format: ClockFormat,
    show_tab_icons: bool,
    show_tab_close_button: bool,
    show_tab_bar_new_button: bool,
    preview_tabs: bool,
    image_toolbar_position: ImageToolbarPosition,
    autoplay_videos: bool,
    extension_editor_recovery: bool,
    status_bar: StatusBarItems,
    speech_model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    speech_locale: Option<&'a str>,
    speech_vocabulary: &'a [String],
    read_aloud: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice: Option<&'a str>,
    voice_speed: u16,
    git: &'a GitSettings,
    local_history: LocalHistorySettings,
    file_display: FileDisplay,
    auto_check_updates: bool,
    auto_check_extension_updates: bool,
    auto_update_agent_clis: bool,
    commit_message_agent: &'a str,
    inline_edit_agent: &'a str,
    inline_edit_model: &'a str,
    #[serde(skip_serializing_if = "PromptSkills::is_empty")]
    prompt_skills: &'a PromptSkills,
    log_level: LogLevel,
    language: &'a str,
    keep_awake: crate::keep_awake::KeepAwakeMode,
}

/// Identities, absolute paths, remote companion, onboarding, and per-window layout.
#[derive(Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Mirrors the independent per-window layout flags already stored in AppConfig"
)]
struct LocalConfig<'a> {
    sidebar_position: SidebarPosition,
    sidebar_width: f32,
    sidebar_visible: bool,
    agent_dock_visible: bool,
    agent_dock_width: f32,
    agent_fullscreen_start: bool,
    agent_rail_collapsed: bool,
    ui_scale: f32,
    terminal_height: f32,
    terminal_shell: &'a str,
    git_profiles: &'a [GitProfile],
    git_profile_bindings: &'a BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    git_panel_workspaces: &'a BTreeMap<String, WorkspaceGitPanelState>,
    remote: &'a RemoteAccessConfig,
    onboarding_completed: bool,
    /// Depends on the machine (Linux only), so it is not shared.
    #[serde(skip_serializing_if = "ShortcutStyle::is_default")]
    shortcut_style: ShortcutStyle,
    /// Depends on the desktop (Linux, Wayland only), so it is not shared.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    capture_desktop_shortcuts: bool,
    /// Project folders are machine paths, and trusting a project's code is a local decision.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    local_formatters: &'a LocalFormatterChoices,
    /// Project folders are machine paths.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    extension_status_hidden: &'a BTreeMap<String, BTreeSet<String>>,
    /// Extension values hold project folders and may hold private server addresses.
    #[serde(skip_serializing_if = "crate::config::ExtensionSettings::is_empty")]
    extension_settings: &'a crate::config::ExtensionSettings,
    /// Commands, project folders, and environment values are machine-specific.
    #[serde(skip_serializing_if = "<[crate::user_mcp::UserMcpServer]>::is_empty")]
    user_mcp_servers: &'a [crate::user_mcp::UserMcpServer],
    /// Profile ids are machine-specific.
    agent_delegation: &'a crate::agent_delegation::AgentDelegationSettings,
    /// SSH host names depend on the machine's SSH config.
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    remote_helper_declined: &'a [String],
    /// Which tips this user saw on this machine.
    #[serde(skip_serializing_if = "crate::chat_tips::ChatTipsProgress::is_default")]
    chat_tips: &'a crate::chat_tips::ChatTipsProgress,
}

impl<'a> ShareableConfig<'a> {
    fn from_config(config: &'a AppConfig) -> Self {
        let (keybindings, extra_keybindings) = split_keybindings_for_saving(&config.keybindings);
        Self {
            schema_version: SCHEMA_VERSION,
            theme_id: config.theme_id.as_str(),
            last_dark_theme: config.last_dark_theme.as_str(),
            last_light_theme: config.last_light_theme.as_str(),
            editor_font_family: config.editor_font_family.as_str(),
            icon_pack: config.icon_pack.as_str(),
            folder_icon_style: config.folder_icon_style,
            app_icon: &config.app_icon,
            font_size: config.font_size,
            tab_size: config.tab_size,
            indent_with_tabs: config.indent_with_tabs,
            soft_wrap: config.soft_wrap,
            soft_wrap_extensions: &config.soft_wrap_extensions,
            show_whitespace: config.show_whitespace,
            indent_guides: config.indent_guides,
            color_picker_extensions: &config.color_picker_extensions,
            minimap: config.minimap,
            minimap_width: config.minimap_width,
            symbol_navigation: config.symbol_navigation,
            symbol_completions: config.symbol_completions,
            bracket_pair_colors: config.bracket_pair_colors,
            extension_language_tools: config.extension_language_tools,
            extension_decorations: config.extension_decorations,
            extension_decorations_hidden: &config.extension_decorations_hidden,
            surround_selection: config.surround_selection,
            sticky_scroll: config.sticky_scroll,
            sticky_scroll_max_lines: config.sticky_scroll_max_lines,
            outline_sidebar: config.outline_sidebar,
            editorconfig: config.editorconfig,
            snippets: config.snippets,
            confirm_delete: config.confirm_delete,
            explorer_respect_gitignore: config.explorer_respect_gitignore,
            explorer_animate_drags: config.explorer_animate_drags,
            todo_markers: &config.todo_markers,
            keymap_preset: config.keymap_preset,
            keybindings,
            extra_keybindings,
            find_mode: config.find_mode,
            autosave: config.autosave,
            autosave_timing: config.autosave_timing,
            format_on_save: config.format_on_save,
            formatter_prompts_dismissed: &config.formatter_prompts_dismissed,
            suggest_language_packs: config.suggest_language_packs,
            language_prompts_dismissed: &config.language_prompts_dismissed,
            formatters: &config.formatters,
            agent_input_font_size: config.agent_input_font_size,
            terminal: config.terminal,
            planned_messages_enabled: config.planned_messages_enabled,
            continue_after_usage_limit: config.continue_after_usage_limit,
            handoff_changed_files: config.handoff_changed_files,
            import_chats_on_add: config.import_chats_on_add,
            agent_lower_priority: config.agent_lower_priority,
            notify_agent_questions: config.notify_agent_questions,
            confirm_quit_with_agents: config.confirm_quit_with_agents,
            routines_enabled: config.routines_enabled,
            cresoedit_mcp_server: config.cresoedit_mcp_server,
            agent_setup_changes: config.agent_setup_changes,
            agent_setup_mcp_servers: config.agent_setup_mcp_servers,
            agent_file_mentions: config.agent_file_mentions,
            agent_prompt_suggestions: config.agent_prompt_suggestions,
            agent_message_times: config.agent_message_times,
            agent_chat_tips: config.agent_chat_tips,
            github_post_agent_reviews: config.github_post_agent_reviews,
            ai_workspace: config.ai_workspace,
            agent_fullscreen_split: config.agent_fullscreen_split,
            agent_chat_tabs_compact: config.agent_chat_tabs_compact,
            agent_tooltip_title_chars: config.agent_tooltip_title_chars,
            clock_format: config.clock_format,
            show_tab_icons: config.show_tab_icons,
            show_tab_close_button: config.show_tab_close_button,
            show_tab_bar_new_button: config.show_tab_bar_new_button,
            preview_tabs: config.preview_tabs,
            image_toolbar_position: config.image_toolbar_position,
            autoplay_videos: config.autoplay_videos,
            extension_editor_recovery: config.extension_editor_recovery,
            status_bar: config.status_bar,
            speech_model: config.speech_model.as_str(),
            speech_locale: config.speech_locale.as_deref(),
            speech_vocabulary: &config.speech_vocabulary,
            read_aloud: config.read_aloud,
            voice: config.voice.as_deref(),
            voice_speed: config.voice_speed,
            git: &config.git,
            local_history: config.local_history,
            file_display: config.file_display,
            auto_check_updates: config.auto_check_updates,
            auto_check_extension_updates: config.auto_check_extension_updates,
            auto_update_agent_clis: config.auto_update_agent_clis,
            commit_message_agent: config.commit_message_agent.as_str(),
            inline_edit_agent: config.inline_edit_agent.as_str(),
            inline_edit_model: config.inline_edit_model.as_str(),
            prompt_skills: &config.prompt_skills,
            log_level: config.log_level,
            language: &config.language,
            keep_awake: config.keep_awake,
        }
    }
}

impl<'a> LocalConfig<'a> {
    fn from_config(config: &'a AppConfig) -> Self {
        Self {
            sidebar_position: config.sidebar_position,
            sidebar_width: config.sidebar_width,
            sidebar_visible: config.sidebar_visible,
            agent_dock_visible: config.agent_dock_visible,
            agent_dock_width: config.agent_dock_width,
            agent_fullscreen_start: config.agent_fullscreen_start,
            agent_rail_collapsed: config.agent_rail_collapsed,
            ui_scale: config.ui_scale,
            terminal_height: config.terminal_height,
            terminal_shell: &config.terminal_shell,
            git_profiles: &config.git_profiles,
            git_profile_bindings: &config.git_profile_bindings,
            git_panel_workspaces: &config.git_panel_workspaces,
            remote: &config.remote,
            onboarding_completed: config.onboarding_completed,
            shortcut_style: config.shortcut_style,
            capture_desktop_shortcuts: config.capture_desktop_shortcuts,
            local_formatters: &config.local_formatters,
            extension_status_hidden: &config.extension_status_hidden,
            extension_settings: &config.extension_settings,
            user_mcp_servers: &config.user_mcp_servers,
            agent_delegation: &config.agent_delegation,
            remote_helper_declined: &config.remote_helper_declined,
            chat_tips: &config.chat_tips,
        }
    }
}

impl AppConfig {
    /// Full `config.toml` body with contiguous `# share` then `# don't share` blocks.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::ConfigSerialize`] when TOML encoding fails.
    pub fn render_toml(&self) -> Result<String, CoreError> {
        let mut out = String::new();
        out.push_str(SHARE_BANNER);
        out.push('\n');
        out.push_str(&render_share_body(self)?);
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
        out.push_str(DONT_SHARE_BANNER);
        out.push('\n');
        out.push_str(&render_local_body(self)?);
        Ok(out)
    }

    /// Shareable preference keys only (no identities, paths, remote, or window layout).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::ConfigSerialize`] when TOML encoding fails.
    pub fn render_shareable_toml(&self) -> Result<String, CoreError> {
        let mut out = String::new();
        out.push_str(SHARE_BANNER);
        out.push('\n');
        out.push_str(&render_share_body(self)?);
        Ok(out)
    }
}

fn render_share_body(config: &AppConfig) -> Result<String, CoreError> {
    let table = value_table(ShareableConfig::from_config(config))?;
    emit_table_with_inline_nests(&table)
}

fn render_local_body(config: &AppConfig) -> Result<String, CoreError> {
    let local = value_table(LocalConfig::from_config(config))?;
    let (roots, tables) = partition_roots_and_tables(local);
    let mut out = String::new();
    if !roots.is_empty() {
        out.push_str(&toml::to_string_pretty(&Value::Table(roots))?);
    }
    if !tables.is_empty() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&toml::to_string_pretty(&Value::Table(tables))?);
    }
    Ok(out)
}

fn value_table(value: impl Serialize) -> Result<toml::Table, CoreError> {
    let mut value = Value::try_from(value).map_err(CoreError::ConfigSerialize)?;
    shorten_floats(&mut value);
    match value {
        Value::Table(table) => Ok(table),
        other => Ok(toml::Table::from_iter([("value".into(), other)])),
    }
}

/// Rewrites every float that came from an `f32` field in its shortest `f32` form.
///
/// `toml` widens `f32` to `f64`, so `1.1_f32` would be written as `1.100000023841858`.
fn shorten_floats(value: &mut Value) {
    match value {
        Value::Float(float) => *float = shortest_f32_form(*float),
        Value::Array(items) => items.iter_mut().for_each(shorten_floats),
        Value::Table(table) => table.iter_mut().for_each(|(_, item)| shorten_floats(item)),
        _ => {}
    }
}

/// The `f64` whose shortest text equals that of the `f32` it was widened from. Values that are
/// not exactly an `f32` stay unchanged.
fn shortest_f32_form(float: f64) -> f64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "checked below: only values that are exactly an f32 are rewritten"
    )]
    let narrow = float as f32;
    if f64::from(narrow).to_bits() != float.to_bits() {
        return float;
    }
    narrow.to_string().parse().unwrap_or(float)
}

/// Emits a table using `key = { ... }` for nested tables so no `[section]` headers appear.
fn emit_table_with_inline_nests(table: &toml::Table) -> Result<String, CoreError> {
    let mut out = String::new();
    for (key, value) in table {
        match value {
            Value::Table(nested) => {
                write!(out, "{} = ", toml_key(key)).map_err(io_fmt_to_core)?;
                emit_inline_table(&mut out, nested)?;
                out.push('\n');
            }
            other => {
                out.push_str(&assignment_line(key, other)?);
            }
        }
    }
    Ok(out)
}

fn emit_inline_table(out: &mut String, table: &toml::Table) -> Result<(), CoreError> {
    out.push('{');
    if table.is_empty() {
        out.push('}');
        return Ok(());
    }
    out.push(' ');
    let mut first = true;
    for (key, value) in table {
        if !first {
            out.push_str(", ");
        }
        first = false;
        write!(out, "{} = ", toml_key(key)).map_err(io_fmt_to_core)?;
        emit_inline_value(out, value)?;
    }
    out.push_str(" }");
    Ok(())
}

fn emit_inline_value(out: &mut String, value: &Value) -> Result<(), CoreError> {
    match value {
        Value::Table(table) => emit_inline_table(out, table),
        Value::Array(items) => {
            out.push('[');
            let mut first = true;
            for item in items {
                if !first {
                    out.push_str(", ");
                }
                first = false;
                emit_inline_value(out, item)?;
            }
            out.push(']');
            Ok(())
        }
        other => {
            out.push_str(&encode_atomic_value(other)?);
            Ok(())
        }
    }
}

/// `key` as TOML writes it: bare when it only has letters, digits, `_`, and `-`, otherwise as a
/// quoted basic string. Map keys (action ids, skill names) come from a user-edited file, so a
/// dot must not open a nested table and a space or colon must not break the file.
fn toml_key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if bare {
        return key.to_owned();
    }
    toml_string(key)
}

/// `value` as a TOML basic string, so nothing in it can end the string early.
#[must_use]
pub fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn assignment_line(key: &str, value: &Value) -> Result<String, CoreError> {
    let mut wrapper = toml::Table::new();
    wrapper.insert(key.to_owned(), value.clone());
    toml::to_string_pretty(&Value::Table(wrapper)).map_err(CoreError::ConfigSerialize)
}

fn encode_atomic_value(value: &Value) -> Result<String, CoreError> {
    let mut wrapper = toml::Table::new();
    wrapper.insert("v".into(), value.clone());
    let encoded = toml::to_string(&Value::Table(wrapper)).map_err(CoreError::ConfigSerialize)?;
    let Some(rest) = encoded.strip_prefix("v = ") else {
        return Ok(encoded);
    };
    Ok(rest.trim_end().to_owned())
}

fn io_fmt_to_core(err: std::fmt::Error) -> CoreError {
    CoreError::Io(std::io::Error::other(err.to_string()))
}

fn is_table_like(value: &Value) -> bool {
    match value {
        Value::Table(_) => true,
        Value::Array(items) => {
            !items.is_empty() && items.iter().all(|item| matches!(item, Value::Table(_)))
        }
        _ => false,
    }
}

fn partition_roots_and_tables(table: toml::Table) -> (toml::Table, toml::Table) {
    let mut roots = toml::Table::new();
    let mut tables = toml::Table::new();
    for (key, value) in table {
        if is_table_like(&value) {
            tables.insert(key, value);
        } else {
            roots.insert(key, value);
        }
    }
    (roots, tables)
}

#[cfg(test)]
mod tests;
