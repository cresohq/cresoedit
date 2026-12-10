use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;

use tempfile::tempdir;

use super::{
    AppConfig, ClockFormat, DEFAULT_AGENT_DOCK_WIDTH, DEFAULT_AGENT_TOOLTIP_TITLE_CHARS,
    DEFAULT_FONT_SIZE, DEFAULT_SIDEBAR_WIDTH, DEFAULT_TERMINAL_HEIGHT, DEFAULT_UI_SCALE,
    ImageToolbarPosition, MAX_AGENT_DOCK_WIDTH, MAX_AGENT_TOOLTIP_TITLE_CHARS, MAX_FONT_SIZE,
    MAX_SIDEBAR_WIDTH, MAX_TERMINAL_HEIGHT, MAX_UI_SCALE, MIN_AGENT_DOCK_WIDTH,
    MIN_AGENT_TOOLTIP_TITLE_CHARS, MIN_FONT_SIZE, MIN_SIDEBAR_WIDTH, MIN_TERMINAL_HEIGHT,
    MIN_UI_SCALE, SCHEMA_VERSION, SidebarPosition, SpeechEngine, StatusBarItems, UI_SCALE_STEP,
};
use crate::{CoreError, LanguageId};

#[test]
fn defaults_match_expected_layout_and_scale_values() {
    let cfg = AppConfig::default();
    assert!(cfg.minimap);
    assert!((cfg.minimap_width - super::DEFAULT_MINIMAP_WIDTH).abs() < f32::EPSILON);
    assert!(cfg.autosave);
    assert_eq!(cfg.autosave_delay_ms, 0);
    assert!(!cfg.soft_wrap);
    assert_eq!(cfg.soft_wrap_extensions, vec!["md", "txt"]);
    assert!(!cfg.show_whitespace);
    assert!(cfg.confirm_delete);
    assert!(cfg.explorer_respect_gitignore);
    assert!(cfg.keybindings.is_empty());
    assert_eq!(cfg.sidebar_position, SidebarPosition::Right);
    assert!((cfg.agent_input_font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
    assert!((cfg.sidebar_width - DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON);
    assert!(!cfg.sidebar_visible);
    assert!((cfg.ui_scale - DEFAULT_UI_SCALE).abs() < f32::EPSILON);
    assert!((cfg.terminal_height - DEFAULT_TERMINAL_HEIGHT).abs() < f32::EPSILON);
    assert!(cfg.show_tab_icons);
    assert!(cfg.show_tab_close_button);
    assert!(!cfg.show_tab_bar_new_button);
    assert!(cfg.preview_tabs);
    assert!(!cfg.format_on_save);
    assert_eq!(cfg.image_toolbar_position, ImageToolbarPosition::Top);
    assert_eq!(cfg.file_display, super::FileDisplay::Path);
    assert_eq!(cfg.status_bar, StatusBarItems::default());
    assert!(cfg.status_bar.git_branch);
    assert!(cfg.status_bar.git_identity);
    assert!(cfg.status_bar.file_path);
    assert!(cfg.status_bar.status_message);
    assert!(cfg.status_bar.settings);
    assert!(!cfg.status_bar.cursor_position);
    assert!(!cfg.status_bar.file_display);
    assert!(!cfg.status_bar.theme);
    assert!(!cfg.onboarding_completed);
}

#[test]
fn onboarding_completed_defaults_false_and_round_trips() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(!AppConfig::load(&path)?.onboarding_completed);

    let cfg = AppConfig {
        onboarding_completed: true,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    assert!(AppConfig::load(&path)?.onboarding_completed);
    Ok(())
}

#[test]
fn keymap_preset_defaults_to_default_and_is_only_written_when_changed() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    AppConfig::default().save_to(&path)?;
    assert!(!fs::read_to_string(&path)?.contains("keymap_preset"));
    assert_eq!(
        AppConfig::load(&path)?.keymap_preset,
        super::KeymapPreset::Default
    );

    let cfg = AppConfig {
        keymap_preset: super::KeymapPreset::Emacs,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    assert!(fs::read_to_string(&path)?.contains("keymap_preset = \"emacs\""));
    assert_eq!(
        AppConfig::load(&path)?.keymap_preset,
        super::KeymapPreset::Emacs
    );
    Ok(())
}

#[test]
fn shortcut_style_defaults_to_linux_and_is_only_written_when_changed() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    let cfg = AppConfig::default();
    assert_eq!(cfg.shortcut_style, super::ShortcutStyle::Linux);
    cfg.save_to(&path)?;
    assert!(!fs::read_to_string(&path)?.contains("shortcut_style"));

    let cfg = AppConfig {
        shortcut_style: super::ShortcutStyle::Macos,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    assert!(fs::read_to_string(&path)?.contains("shortcut_style = \"macos\""));
    assert_eq!(
        AppConfig::load(&path)?.shortcut_style,
        super::ShortcutStyle::Macos
    );
    Ok(())
}

#[test]
fn tts_voice_is_unset_until_chosen_and_a_chosen_voice_stays() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    let cfg = AppConfig::default();
    assert_eq!(cfg.tts_model, None);
    cfg.save_to(&path)?;
    assert!(!fs::read_to_string(&path)?.contains("tts_model"));
    assert_eq!(AppConfig::load(&path)?.tts_model, None);

    // Older builds wrote the German default; it loads as an explicit choice.
    fs::write(
        &path,
        format!("schema_version = {SCHEMA_VERSION}\ntts_model = \"de-thorsten-medium\"\n"),
    )?;
    assert_eq!(
        AppConfig::load(&path)?.tts_model.as_deref(),
        Some("de-thorsten-medium")
    );
    Ok(())
}

#[test]
fn capture_desktop_shortcuts_is_off_by_default_local_and_only_written_when_on()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    let cfg = AppConfig::default();
    assert!(!cfg.capture_desktop_shortcuts);
    cfg.save_to(&path)?;
    assert!(!fs::read_to_string(&path)?.contains("capture_desktop_shortcuts"));

    let cfg = AppConfig {
        capture_desktop_shortcuts: true,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    let text = fs::read_to_string(&path)?;
    let dont_share = text
        .find(crate::config_share::DONT_SHARE_BANNER)
        .ok_or("missing don't-share banner")?;
    let key = text
        .find("capture_desktop_shortcuts = true")
        .ok_or("missing key")?;
    assert!(key > dont_share, "the setting depends on the desktop");
    assert!(AppConfig::load(&path)?.capture_desktop_shortcuts);
    Ok(())
}

#[test]
fn compact_chat_tabs_default_off_and_round_trip_as_a_shared_preference()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(!AppConfig::load(&path)?.agent_chat_tabs_compact);

    let cfg = AppConfig {
        agent_chat_tabs_compact: true,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    assert!(AppConfig::load(&path)?.agent_chat_tabs_compact);
    let shareable = cfg.render_shareable_toml()?;
    assert!(shareable.contains("agent_chat_tabs_compact = true"));
    Ok(())
}

#[test]
fn outline_sidebar_defaults_on_and_round_trips_as_a_shared_preference() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(AppConfig::load(&path)?.outline_sidebar);

    let cfg = AppConfig {
        outline_sidebar: false,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    assert!(!AppConfig::load(&path)?.outline_sidebar);
    let shareable = cfg.render_shareable_toml()?;
    assert!(shareable.contains("outline_sidebar = false"));
    Ok(())
}

#[test]
fn clock_format_and_tooltip_length_default_round_trip_and_clamp() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    let loaded = AppConfig::load(&path)?;
    assert_eq!(loaded.clock_format, ClockFormat::System);
    assert_eq!(
        loaded.agent_tooltip_title_chars,
        DEFAULT_AGENT_TOOLTIP_TITLE_CHARS
    );

    let cfg = AppConfig {
        clock_format: ClockFormat::TwelveHour,
        agent_tooltip_title_chars: 96,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    let loaded = AppConfig::load(&path)?;
    assert_eq!(loaded.clock_format, ClockFormat::TwelveHour);
    assert_eq!(loaded.agent_tooltip_title_chars, 96);

    let mut cfg = AppConfig {
        agent_tooltip_title_chars: 100_000,
        ..AppConfig::default()
    };
    cfg.clamp_values();
    assert_eq!(cfg.agent_tooltip_title_chars, MAX_AGENT_TOOLTIP_TITLE_CHARS);
    assert_eq!(
        cfg.set_agent_tooltip_title_chars(0),
        MIN_AGENT_TOOLTIP_TITLE_CHARS
    );
    Ok(())
}

#[test]
fn file_display_formats_path_or_basename() {
    use super::FileDisplay;

    assert_eq!(
        FileDisplay::Path.format_path("src/app/main.rs"),
        "src/app/main.rs"
    );
    assert_eq!(FileDisplay::Name.format_path("src/app/main.rs"), "main.rs");
    assert_eq!(FileDisplay::Name.format_path("README.md"), "README.md");
    assert_eq!(FileDisplay::Name.format_path(""), "");
}

#[test]
fn file_display_loads_legacy_git_file_display_alias() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        format!("schema_version = {SCHEMA_VERSION}\ngit_file_display = \"name\"\n"),
    )?;
    let loaded = AppConfig::load(&path)?;
    assert_eq!(loaded.file_display, super::FileDisplay::Name);
    Ok(())
}

#[test]
fn indent_guides_default_on_and_round_trip() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    let mut cfg = AppConfig::default();
    assert!(cfg.indent_guides);
    cfg.indent_guides = false;
    cfg.save_to(&path)?;
    assert!(!AppConfig::load(&path)?.indent_guides);

    // Configs written before the setting existed keep the guides on.
    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(AppConfig::load(&path)?.indent_guides);
    Ok(())
}

#[test]
fn agent_dock_width_keeps_saved_widths_and_clamps_to_its_limits() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    // A dock dragged to the former maximum (720) loads unchanged.
    fs::write(
        &path,
        format!("schema_version = {SCHEMA_VERSION}\nagent_dock_width = 720.0\n"),
    )?;
    assert!((AppConfig::load(&path)?.agent_dock_width - 720.0).abs() < f32::EPSILON);

    // Wider saved values stop at the maximum, narrower ones at the minimum.
    fs::write(
        &path,
        format!("schema_version = {SCHEMA_VERSION}\nagent_dock_width = 5000.0\n"),
    )?;
    let loaded = AppConfig::load(&path)?.agent_dock_width;
    assert!((loaded - MAX_AGENT_DOCK_WIDTH).abs() < f32::EPSILON);

    let mut cfg = AppConfig::default();
    assert!((cfg.set_agent_dock_width(750.0) - 750.0).abs() < f32::EPSILON);
    assert!((cfg.set_agent_dock_width(5000.0) - MAX_AGENT_DOCK_WIDTH).abs() < f32::EPSILON);
    assert!((cfg.set_agent_dock_width(10.0) - MIN_AGENT_DOCK_WIDTH).abs() < f32::EPSILON);
    assert!((cfg.set_agent_dock_width(f32::NAN) - DEFAULT_AGENT_DOCK_WIDTH).abs() < f32::EPSILON);
    Ok(())
}

#[test]
fn tab_close_button_defaults_on_and_keeps_an_explicit_off() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    // Configs without the key (fresh installs, older files) show the button.
    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(AppConfig::load(&path)?.show_tab_close_button);

    // An explicit choice to hide it survives loading.
    fs::write(
        &path,
        format!("schema_version = {SCHEMA_VERSION}\nshow_tab_close_button = false\n"),
    )?;
    assert!(!AppConfig::load(&path)?.show_tab_close_button);

    let cfg = AppConfig {
        show_tab_close_button: false,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    assert!(fs::read_to_string(&path)?.contains("show_tab_close_button = false"));
    assert!(!AppConfig::load(&path)?.show_tab_close_button);
    Ok(())
}

#[test]
fn explorer_respect_gitignore_round_trips_and_defaults() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    let mut cfg = AppConfig::default();
    assert!(cfg.explorer_respect_gitignore);
    cfg.explorer_respect_gitignore = false;
    cfg.save_to(&path)?;
    assert!(!AppConfig::load(&path)?.explorer_respect_gitignore);

    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(AppConfig::load(&path)?.explorer_respect_gitignore);
    Ok(())
}

#[test]
fn explorer_animate_drags_round_trips_and_defaults_on() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    let mut cfg = AppConfig::default();
    assert!(cfg.explorer_animate_drags);
    cfg.explorer_animate_drags = false;
    cfg.save_to(&path)?;
    assert!(!AppConfig::load(&path)?.explorer_animate_drags);

    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(AppConfig::load(&path)?.explorer_animate_drags);
    Ok(())
}

#[test]
fn soft_wrap_exceptions_apply_when_global_wrap_is_off() {
    let mut cfg = AppConfig::default();
    assert!(!cfg.soft_wrap);
    assert!(cfg.effective_soft_wrap(Some(Path::new("README.md")), LanguageId::Markdown));
    assert!(cfg.effective_soft_wrap(Some(Path::new("notes.TXT")), LanguageId::PlainText));
    assert!(!cfg.effective_soft_wrap(Some(Path::new("main.rs")), LanguageId::Rust));
    assert!(cfg.effective_soft_wrap(None, LanguageId::Markdown));
    assert!(!cfg.effective_soft_wrap(None, LanguageId::Rust));

    cfg.soft_wrap_extensions = AppConfig::parse_soft_wrap_extensions(" .rst, MD ; txt, md ");
    assert_eq!(cfg.soft_wrap_extensions, vec!["rst", "md", "txt"]);
    assert_eq!(cfg.format_soft_wrap_extensions(), "rst, md, txt");

    assert!(cfg.symbol_navigation);
    assert!(cfg.symbol_completions);
    assert!(!cfg.bracket_pair_colors);
    assert!(cfg.surround_selection);
    assert!(cfg.editorconfig);
    assert!(cfg.snippets);
    assert!(cfg.color_picker_enabled_for_path(Some(Path::new("theme.json"))));
    assert!(cfg.color_picker_enabled_for_path(None));

    cfg.color_picker_extensions = AppConfig::parse_extension_list(" .JSON, css ; json ");
    assert_eq!(cfg.color_picker_extensions, vec!["json", "css"]);
    assert_eq!(cfg.format_color_picker_extensions(), "json, css");
    assert!(cfg.color_picker_enabled_for_path(Some(Path::new("/a/theme.JSON"))));
    assert!(cfg.color_picker_enabled_for_path(Some(Path::new("app.css"))));
    assert!(!cfg.color_picker_enabled_for_path(Some(Path::new("dump.sql"))));
    assert!(!cfg.color_picker_enabled_for_path(None));
    assert!(cfg.effective_soft_wrap(Some(Path::new("doc.rst")), LanguageId::PlainText));

    cfg.soft_wrap = true;
    assert!(cfg.effective_soft_wrap(Some(Path::new("main.rs")), LanguageId::Rust));
}

#[test]
fn config_round_trips_and_clamps_extremes() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    let mut keybindings = BTreeMap::new();
    keybindings.insert(String::from("quick_open"), vec![String::from("cmd-k")]);

    let mut cfg = AppConfig {
        theme_id: "custom-light".into(),
        last_dark_theme: "creso-obsidian".into(),
        last_light_theme: "custom-light".into(),
        editor_font_family: "Menlo".into(),
        folder_icon_style: crate::icon_pack::FolderIconStyle::Semantic,
        icon_pack: "minimal".into(),
        font_size: 16.0,
        tab_size: 2,
        soft_wrap: true,
        soft_wrap_extensions: vec!["md".into(), "txt".into(), "log".into()],
        color_picker_extensions: vec!["json".into(), "css".into()],
        symbol_navigation: false,
        symbol_completions: false,
        bracket_pair_colors: true,
        surround_selection: false,
        sticky_scroll: true,
        sticky_scroll_max_lines: 3,
        editorconfig: false,
        snippets: false,
        confirm_delete: false,
        keybindings,
        find_mode: super::FindMode::FindOnly,
        autosave: true,
        autosave_delay_ms: 800,
        format_on_save: true,
        sidebar_position: SidebarPosition::Left,
        sidebar_width: 320.0,
        sidebar_visible: false,
        agent_dock_visible: true,
        agent_dock_width: 410.0,
        agent_input_font_size: 19.0,
        agent_fullscreen_split: true,
        ui_scale: 1.2,
        terminal_height: 300.0,
        show_tab_icons: false,
        show_tab_close_button: false,
        show_tab_bar_new_button: true,
        preview_tabs: false,
        image_toolbar_position: ImageToolbarPosition::Bottom,
        status_bar: StatusBarItems {
            git_branch: false,
            cursor_position: true,
            theme: true,
            ..StatusBarItems::default()
        },
        speech_engine: SpeechEngine::Local,
        speech_model: String::from("small-q5_1"),
        tts_model: Some(String::from("en-lessac-medium")),
        speech_locale: Some(String::from("de-DE")),
        git_profiles: Vec::new(),
        git_profile_bindings: BTreeMap::new(),
        git_panel_workspaces: BTreeMap::new(),
        git: crate::GitSettings::default(),
        auto_check_updates: false,
        commit_message_agent: String::from("claude"),
        inline_edit_agent: String::from("codex"),
        inline_edit_model: String::from("gpt-5.6-luna"),
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;

    let loaded = AppConfig::load(&path)?;
    assert_eq!(loaded, cfg);

    cfg.adjust_font_size(100.0);
    assert!((cfg.font_size - MAX_FONT_SIZE).abs() < f32::EPSILON);
    cfg.adjust_font_size(-100.0);
    assert!((cfg.font_size - MIN_FONT_SIZE).abs() < f32::EPSILON);
    cfg.reset_font_size();
    assert!((cfg.font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
    Ok(())
}

#[test]
fn clamping_and_helpers_handle_bounds_and_non_finite_values() {
    let mut cfg = AppConfig {
        font_size: f32::NAN,
        agent_input_font_size: f32::INFINITY,
        sidebar_width: f32::INFINITY,
        ui_scale: f32::NEG_INFINITY,
        terminal_height: f32::NAN,
        ..AppConfig::default()
    };
    cfg.clamp_values();
    assert!((cfg.font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
    assert!((cfg.agent_input_font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
    cfg.set_agent_input_font_size(MIN_FONT_SIZE - 1.0);
    assert!((cfg.agent_input_font_size - MIN_FONT_SIZE).abs() < f32::EPSILON);
    cfg.set_agent_input_font_size(MAX_FONT_SIZE + 1.0);
    assert!((cfg.agent_input_font_size - MAX_FONT_SIZE).abs() < f32::EPSILON);
    assert!((cfg.sidebar_width - DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON);
    assert!((cfg.ui_scale - DEFAULT_UI_SCALE).abs() < f32::EPSILON);
    assert!((cfg.terminal_height - DEFAULT_TERMINAL_HEIGHT).abs() < f32::EPSILON);

    assert!((cfg.set_sidebar_width(50.0) - MIN_SIDEBAR_WIDTH).abs() < f32::EPSILON);
    assert!((cfg.set_sidebar_width(999.0) - MAX_SIDEBAR_WIDTH).abs() < f32::EPSILON);
    assert!((cfg.set_sidebar_width(f32::NAN) - DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON);

    assert!((cfg.set_terminal_height(20.0) - MIN_TERMINAL_HEIGHT).abs() < f32::EPSILON);
    assert!((cfg.set_terminal_height(2000.0) - MAX_TERMINAL_HEIGHT).abs() < f32::EPSILON);
    assert!(
        (cfg.set_terminal_height(f32::INFINITY) - DEFAULT_TERMINAL_HEIGHT).abs() < f32::EPSILON
    );

    assert_eq!(cfg.toggle_sidebar_position(), SidebarPosition::Left);
    assert_eq!(cfg.toggle_sidebar_position(), SidebarPosition::Right);
}

#[test]
fn adjust_ui_scale_avoids_float_drift_and_clamps() {
    let mut cfg = AppConfig::default();

    assert!((cfg.adjust_ui_scale(UI_SCALE_STEP) - 1.1).abs() < 1e-6);
    assert!((cfg.adjust_ui_scale(UI_SCALE_STEP) - 1.2).abs() < 1e-6);
    assert!((cfg.adjust_ui_scale(UI_SCALE_STEP) - 1.3).abs() < 1e-6);
    assert_eq!(format!("{:.2}", cfg.ui_scale), "1.30");

    assert!((cfg.adjust_ui_scale(5.0) - MAX_UI_SCALE).abs() < f32::EPSILON);
    assert!((cfg.adjust_ui_scale(-5.0) - MIN_UI_SCALE).abs() < f32::EPSILON);
    assert!((cfg.reset_ui_scale() - DEFAULT_UI_SCALE).abs() < f32::EPSILON);
}

#[test]
fn preserve_window_layout_keeps_panel_state_while_adopting_shared_prefs() {
    let local = AppConfig {
        sidebar_visible: false,
        agent_dock_visible: false,
        sidebar_position: SidebarPosition::Right,
        sidebar_width: 280.0,
        agent_dock_width: 360.0,
        agent_rail_collapsed: true,
        terminal_height: 220.0,
        ui_scale: 1.3,
        theme_id: "local-theme".into(),
        soft_wrap: false,
        ..AppConfig::default()
    };
    let mut incoming = AppConfig {
        sidebar_visible: true,
        agent_dock_visible: true,
        sidebar_position: SidebarPosition::Left,
        sidebar_width: 400.0,
        agent_dock_width: 500.0,
        terminal_height: 340.0,
        ui_scale: 0.8,
        theme_id: "shared-theme".into(),
        soft_wrap: true,
        autosave: false,
        ..AppConfig::default()
    };

    incoming.preserve_window_layout(&local);

    assert!(!incoming.sidebar_visible);
    assert!(!incoming.agent_dock_visible);
    assert_eq!(incoming.sidebar_position, SidebarPosition::Right);
    assert!((incoming.sidebar_width - 280.0).abs() < f32::EPSILON);
    assert!((incoming.agent_dock_width - 360.0).abs() < f32::EPSILON);
    assert!(incoming.agent_rail_collapsed);
    assert!((incoming.terminal_height - 220.0).abs() < f32::EPSILON);
    assert!((incoming.ui_scale - 1.3).abs() < f32::EPSILON);
    assert_eq!(incoming.theme_id, "shared-theme");
    assert!(incoming.soft_wrap);
    assert!(!incoming.autosave);
}

#[test]
fn schema_v1_config_round_trips_and_rejects_unsupported_versions() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    let cfg = AppConfig {
        font_size: 15.0,
        tab_size: 2,
        soft_wrap: true,
        autosave_delay_ms: 900,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;

    let loaded = AppConfig::load(&path)?;
    assert_eq!(loaded.schema_version, SCHEMA_VERSION);
    assert!((loaded.font_size - 15.0).abs() < f32::EPSILON);
    assert_eq!(loaded.tab_size, 2);
    assert!(loaded.soft_wrap);
    assert_eq!(loaded.autosave_delay_ms, 900);

    fs::write(&path, "schema_version = 9\ntheme_id = \"one-dark\"\n")?;
    assert!(matches!(
        AppConfig::load(&path),
        Err(CoreError::UnsupportedSchema {
            found: 9,
            expected: SCHEMA_VERSION
        })
    ));

    let recovered = AppConfig::load_or_default(&path).config;
    assert_eq!(recovered, AppConfig::default());
    let backups = fs::read_dir(dir.path())?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("config-recovery")
        })
        .count();
    assert_eq!(backups, 1);
    Ok(())
}

#[test]
fn show_whitespace_round_trips_and_defaults_off_for_old_configs() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    let cfg = AppConfig {
        show_whitespace: true,
        ..AppConfig::default()
    };
    cfg.save_to(&path)?;
    assert!(fs::read_to_string(&path)?.contains("show_whitespace = true"));
    assert!(AppConfig::load(&path)?.show_whitespace);

    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    assert!(!AppConfig::load(&path)?.show_whitespace);
    Ok(())
}

#[test]
fn minimap_width_is_clamped_to_its_range() {
    let mut cfg = AppConfig::default();
    assert!((cfg.set_minimap_width(10.0) - super::MIN_MINIMAP_WIDTH).abs() < f32::EPSILON);
    assert!((cfg.set_minimap_width(999.0) - super::MAX_MINIMAP_WIDTH).abs() < f32::EPSILON);
    assert!((cfg.set_minimap_width(f32::NAN) - super::DEFAULT_MINIMAP_WIDTH).abs() < f32::EPSILON);
    cfg.minimap_width = 5.0;
    cfg.clamp_values();
    assert!((cfg.minimap_width - super::MIN_MINIMAP_WIDTH).abs() < f32::EPSILON);
}

#[test]
fn sticky_scroll_is_off_by_default_and_its_line_count_is_clamped() {
    let mut cfg = AppConfig::default();
    assert!(!cfg.sticky_scroll);
    assert_eq!(cfg.sticky_scroll_max_lines, 5);
    cfg.sticky_scroll_max_lines = 0;
    cfg.clamp_values();
    assert_eq!(cfg.sticky_scroll_max_lines, 1);
    cfg.sticky_scroll_max_lines = 99;
    cfg.clamp_values();
    assert_eq!(cfg.sticky_scroll_max_lines, 10);
}

#[test]
fn dismissed_formatter_prompts_round_trip_and_reset() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");

    // Configs written before the setting existed ask about every tool.
    fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
    let mut cfg = AppConfig::load(&path)?;
    assert_eq!(cfg.formatter_prompts_dismissed, Vec::<String>::new());
    assert!(!cfg.formatter_prompt_dismissed("biome"));

    assert!(cfg.dismiss_formatter_prompt("ruff"));
    assert!(cfg.dismiss_formatter_prompt("biome"));
    assert!(!cfg.dismiss_formatter_prompt("biome"));
    cfg.save_to(&path)?;

    let mut loaded = AppConfig::load(&path)?;
    assert_eq!(loaded.formatter_prompts_dismissed, vec!["biome", "ruff"]);
    assert!(loaded.formatter_prompt_dismissed("biome"));
    assert!(!loaded.formatter_prompt_dismissed("prettier"));

    assert!(loaded.reset_formatter_prompts());
    assert!(!loaded.reset_formatter_prompts());
    loaded.save_to(&path)?;
    assert_eq!(
        AppConfig::load(&path)?.formatter_prompts_dismissed,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn dictation_uses_local_whisper_where_the_system_has_no_engine() {
    // Written out per platform instead of asking `system_available`: macOS and Windows must keep
    // their system engine.
    let has_system_engine = cfg!(any(target_os = "macos", target_os = "windows"));
    let expected = if has_system_engine {
        SpeechEngine::System
    } else {
        SpeechEngine::Local
    };
    assert_eq!(SpeechEngine::system_available(), has_system_engine);
    assert_eq!(SpeechEngine::System.on_this_platform(), expected);
    assert_eq!(SpeechEngine::Local.on_this_platform(), SpeechEngine::Local);

    // The stored choice stays "system" everywhere, so a config shared with a Mac is not rewritten.
    let mut cfg = AppConfig::default();
    cfg.clamp_values();
    assert_eq!(cfg.speech_engine, SpeechEngine::System);
    assert_eq!(cfg.dictation_engine(), expected);
    cfg.speech_engine = SpeechEngine::Local;
    assert_eq!(cfg.dictation_engine(), SpeechEngine::Local);
}
