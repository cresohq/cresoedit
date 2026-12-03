//! Annotated `config.toml` rendering: shareable preferences vs. local-only data.
//!
//! CresoEdit keeps a single `config.toml`. On save, comments mark which keys are safe to
//! copy/publish and which hold identities, absolute paths, or window layout.
//!
//! Nested share preferences are written as inline tables so the `# share` block stays
//! contiguous. TOML forbids bare keys after a `[table]` header; without inlining, share
//! tables would force don't-share roots into the wrong section.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;
use toml::Value;

use crate::{
    CoreError, FileDisplay, FindMode, GitProfile, GitSettings, ImageToolbarPosition, LogLevel,
    RemoteAccessConfig, SidebarPosition, SpeechEngine, StatusBarItems, WorkspaceGitPanelState,
    config::{AppConfig, SCHEMA_VERSION},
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
    font_size: f32,
    tab_size: usize,
    soft_wrap: bool,
    soft_wrap_extensions: &'a [String],
    color_picker_extensions: &'a [String],
    symbol_navigation: bool,
    confirm_delete: bool,
    explorer_respect_gitignore: bool,
    keybindings: &'a BTreeMap<String, String>,
    find_mode: FindMode,
    autosave: bool,
    autosave_delay_ms: u64,
    agent_input_font_size: f32,
    planned_messages_enabled: bool,
    agent_fullscreen_split: bool,
    show_tab_icons: bool,
    show_tab_close_button: bool,
    show_tab_bar_new_button: bool,
    preview_tabs: bool,
    image_toolbar_position: ImageToolbarPosition,
    status_bar: StatusBarItems,
    speech_engine: SpeechEngine,
    speech_model: &'a str,
    tts_model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    speech_locale: Option<&'a str>,
    git: &'a GitSettings,
    file_display: FileDisplay,
    auto_check_updates: bool,
    commit_message_agent: &'a str,
    #[serde(skip_serializing_if = "PromptSkills::is_empty")]
    prompt_skills: &'a PromptSkills,
    log_level: LogLevel,
}

/// Identities, absolute paths, remote companion, onboarding, and per-window layout.
#[derive(Serialize)]
struct LocalConfig<'a> {
    sidebar_position: SidebarPosition,
    sidebar_width: f32,
    sidebar_visible: bool,
    agent_dock_visible: bool,
    agent_dock_width: f32,
    ui_scale: f32,
    terminal_height: f32,
    git_profiles: &'a [GitProfile],
    git_profile_bindings: &'a BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    git_panel_workspaces: &'a BTreeMap<String, WorkspaceGitPanelState>,
    remote: &'a RemoteAccessConfig,
    onboarding_completed: bool,
}

impl<'a> ShareableConfig<'a> {
    fn from_config(config: &'a AppConfig) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            theme_id: config.theme_id.as_str(),
            last_dark_theme: config.last_dark_theme.as_str(),
            last_light_theme: config.last_light_theme.as_str(),
            editor_font_family: config.editor_font_family.as_str(),
            icon_pack: config.icon_pack.as_str(),
            folder_icon_style: config.folder_icon_style,
            font_size: config.font_size,
            tab_size: config.tab_size,
            soft_wrap: config.soft_wrap,
            soft_wrap_extensions: &config.soft_wrap_extensions,
            color_picker_extensions: &config.color_picker_extensions,
            symbol_navigation: config.symbol_navigation,
            confirm_delete: config.confirm_delete,
            explorer_respect_gitignore: config.explorer_respect_gitignore,
            keybindings: &config.keybindings,
            find_mode: config.find_mode,
            autosave: config.autosave,
            autosave_delay_ms: config.autosave_delay_ms,
            agent_input_font_size: config.agent_input_font_size,
            planned_messages_enabled: config.planned_messages_enabled,
            agent_fullscreen_split: config.agent_fullscreen_split,
            show_tab_icons: config.show_tab_icons,
            show_tab_close_button: config.show_tab_close_button,
            show_tab_bar_new_button: config.show_tab_bar_new_button,
            preview_tabs: config.preview_tabs,
            image_toolbar_position: config.image_toolbar_position,
            status_bar: config.status_bar,
            speech_engine: config.speech_engine,
            speech_model: config.speech_model.as_str(),
            tts_model: config.tts_model.as_str(),
            speech_locale: config.speech_locale.as_deref(),
            git: &config.git,
            file_display: config.file_display,
            auto_check_updates: config.auto_check_updates,
            commit_message_agent: config.commit_message_agent.as_str(),
            prompt_skills: &config.prompt_skills,
            log_level: config.log_level,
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
            ui_scale: config.ui_scale,
            terminal_height: config.terminal_height,
            git_profiles: &config.git_profiles,
            git_profile_bindings: &config.git_profile_bindings,
            git_panel_workspaces: &config.git_panel_workspaces,
            remote: &config.remote,
            onboarding_completed: config.onboarding_completed,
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
    match Value::try_from(value).map_err(CoreError::ConfigSerialize)? {
        Value::Table(table) => Ok(table),
        other => Ok(toml::Table::from_iter([("value".into(), other)])),
    }
}

/// Emits a table using `key = { ... }` for nested tables so no `[section]` headers appear.
fn emit_table_with_inline_nests(table: &toml::Table) -> Result<String, CoreError> {
    let mut out = String::new();
    for (key, value) in table {
        match value {
            Value::Table(nested) => {
                write!(out, "{key} = ").map_err(io_fmt_to_core)?;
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
        write!(out, "{key} = ").map_err(io_fmt_to_core)?;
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
mod tests {
    use std::collections::BTreeMap;
    use std::error::Error;

    use super::{DONT_SHARE_BANNER, SHARE_BANNER};
    use crate::{AppConfig, GitProfile, SCHEMA_VERSION};

    #[test]
    fn render_toml_keeps_share_block_before_dont_share() -> Result<(), Box<dyn Error>> {
        let mut cfg = AppConfig {
            theme_id: "creso-abyssal".into(),
            font_size: 12.0,
            sidebar_width: 300.0,
            ui_scale: 1.25,
            onboarding_completed: true,
            ..AppConfig::default()
        };
        cfg.git_profiles
            .push(GitProfile::new("Work", "Ada", "ada@example.com"));
        let profile_id = cfg
            .git_profiles
            .first()
            .map_or_else(String::new, |profile| profile.id.clone());
        cfg.git_profile_bindings
            .insert("/tmp/demo".into(), profile_id);
        cfg.prompt_skills
            .save("jira", "use noformat".into(), None)?;

        let rendered = cfg.render_toml()?;
        let share_at = rendered.find(SHARE_BANNER).ok_or("missing share banner")?;
        let dont_at = rendered
            .find(DONT_SHARE_BANNER)
            .ok_or("missing don't-share banner")?;
        assert!(share_at < dont_at);

        let share = &rendered[..dont_at];
        let local = &rendered[dont_at..];
        assert!(share.contains("creso-abyssal"));
        assert!(share.contains("git = {") || share.contains("git={"));
        assert!(share.contains("status_bar = {") || share.contains("status_bar={"));
        assert!(share.contains("jira"));
        assert!(
            !share.contains("\n[") && !share.contains("\n[["),
            "share block must not open TOML headers: {share}"
        );
        assert!(!share.contains("ada@example.com"));
        assert!(!share.contains("sidebar_width"));

        assert!(local.contains("sidebar_width"));
        assert!(local.contains("ada@example.com"));
        assert!(local.contains("[[git_profiles]]") || local.contains("git_profiles"));
        assert!(!local.contains("creso-abyssal"));

        let loaded: AppConfig = toml::from_str(&rendered)?;
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);
        assert_eq!(loaded.theme_id, cfg.theme_id);
        assert!((loaded.font_size - cfg.font_size).abs() < f32::EPSILON);
        assert!((loaded.sidebar_width - cfg.sidebar_width).abs() < f32::EPSILON);
        assert!((loaded.ui_scale - cfg.ui_scale).abs() < f32::EPSILON);
        assert_eq!(loaded.git_profiles, cfg.git_profiles);
        assert_eq!(loaded.git_profile_bindings, cfg.git_profile_bindings);
        assert_eq!(loaded.prompt_skills, cfg.prompt_skills);
        assert_eq!(loaded.git, cfg.git);
        assert_eq!(loaded.status_bar, cfg.status_bar);
        assert!(loaded.onboarding_completed);
        Ok(())
    }

    #[test]
    fn render_shareable_toml_omits_identities_and_paths() -> Result<(), Box<dyn Error>> {
        let mut cfg = AppConfig {
            theme_id: "creso-daylight".into(),
            soft_wrap: true,
            ..AppConfig::default()
        };
        cfg.git_profiles
            .push(GitProfile::new("Private", "Ada", "ada@example.com"));
        cfg.git_profile_bindings
            .insert("/Users/ada/code".into(), "profile-id".into());
        cfg.git_panel_workspaces.insert(
            "/Users/ada/code".into(),
            crate::WorkspaceGitPanelState::default(),
        );

        let shareable = cfg.render_shareable_toml()?;
        assert!(shareable.contains(SHARE_BANNER));
        assert!(!shareable.contains(DONT_SHARE_BANNER));
        assert!(shareable.contains("creso-daylight"));
        assert!(!shareable.contains("ada@example.com"));
        assert!(!shareable.contains("git_profiles"));
        assert!(!shareable.contains("/Users/ada/code"));
        assert!(!shareable.contains("sidebar_width"));
        assert!(!shareable.contains("onboarding_completed"));
        assert!(!shareable.contains("[remote]"));
        Ok(())
    }

    #[test]
    fn save_to_writes_contiguous_share_then_local() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.toml");
        let cfg = AppConfig {
            font_size: 13.0,
            ..AppConfig::default()
        };
        cfg.save_to(&path)?;
        let raw = std::fs::read_to_string(&path)?;
        let share_at = raw.find(SHARE_BANNER).ok_or("missing share banner")?;
        let dont_at = raw
            .find(DONT_SHARE_BANNER)
            .ok_or("missing don't-share banner")?;
        assert!(share_at < dont_at);
        assert!(
            !raw[..dont_at].contains("\n[") && !raw[..dont_at].contains("\n[["),
            "share block must stay free of table headers"
        );
        let loaded = AppConfig::load(&path)?;
        assert!((loaded.font_size - 13.0).abs() < f32::EPSILON);
        assert!((loaded.sidebar_width - cfg.sidebar_width).abs() < f32::EPSILON);
        assert_eq!(loaded.git, cfg.git);
        Ok(())
    }

    #[test]
    fn empty_bindings_still_serialize_under_share() -> Result<(), Box<dyn Error>> {
        let cfg = AppConfig {
            keybindings: BTreeMap::new(),
            ..AppConfig::default()
        };
        let shareable = cfg.render_shareable_toml()?;
        assert!(shareable.contains("keybindings = {"));
        Ok(())
    }
}
