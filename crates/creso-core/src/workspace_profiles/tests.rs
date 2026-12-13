use super::*;
use crate::config::{AppConfig, KeymapPreset, SidebarPosition};

fn themes(id: &str) -> Option<bool> {
    match id {
        "creso-dark" | "night" => Some(true),
        "creso-light" | "paper" => Some(false),
        _ => None,
    }
}

fn custom_config() -> AppConfig {
    let mut config = AppConfig {
        sidebar_visible: false,
        sidebar_position: SidebarPosition::Left,
        agent_dock_visible: true,
        theme_id: "paper".into(),
        editor_font_family: "Iosevka".into(),
        font_size: 17.0,
        keymap_preset: KeymapPreset::Emacs,
        commit_message_agent: "codex".into(),
        inline_edit_agent: "claude".into(),
        inline_edit_model: "fast".into(),
        ..AppConfig::default()
    };
    config.set_sidebar_width(400.0);
    config.set_agent_dock_width(500.0);
    config.set_terminal_height(333.0);
    config
        .keybindings
        .insert("quick_open".into(), vec!["cmd-t".into()]);
    config
}

#[test]
fn capture_then_apply_restores_the_setup() {
    let source = custom_config();
    let profile = ProfileSettings::capture(&source, true);
    assert_eq!(profile.terminal_open, Some(true));

    let mut target = AppConfig::default();
    let report = profile.apply_to(&mut target, themes);

    assert_eq!(report, ApplyReport::default());
    assert!(!target.sidebar_visible);
    assert_eq!(target.sidebar_position, SidebarPosition::Left);
    assert!((target.sidebar_width - 400.0).abs() < f32::EPSILON);
    assert!(target.agent_dock_visible);
    assert!((target.agent_dock_width - 500.0).abs() < f32::EPSILON);
    assert!((target.terminal_height - 333.0).abs() < f32::EPSILON);
    assert_eq!(target.theme_id, "paper");
    assert_eq!(target.last_light_theme, "paper");
    assert_eq!(target.editor_font_family, "Iosevka");
    assert!((target.font_size - 17.0).abs() < f32::EPSILON);
    assert_eq!(target.keymap_preset, KeymapPreset::Emacs);
    assert_eq!(target.keybindings, source.keybindings);
    assert_eq!(target.commit_message_agent, "codex");
    assert_eq!(target.inline_edit_agent, "claude");
    assert_eq!(target.inline_edit_model, "fast");
}

#[test]
fn applying_leaves_settings_outside_the_profile_alone() {
    let profile = ProfileSettings::capture(&custom_config(), false);
    let mut target = AppConfig {
        tab_size: 8,
        autosave: false,
        ..AppConfig::default()
    };
    target
        .git_profiles
        .push(crate::GitProfile::new("Work", "A", "a@example.com"));
    let before = target.clone();

    profile.apply_to(&mut target, themes);

    assert_eq!(target.tab_size, 8);
    assert!(!target.autosave);
    assert_eq!(target.git_profiles, before.git_profiles);
    assert_eq!(target.remote, before.remote);
    assert_eq!(target.ui_scale, before.ui_scale);
}

#[test]
fn a_missing_theme_keeps_the_current_one() {
    let profile = ProfileSettings {
        theme_id: Some("gone".into()),
        font_size: Some(20.0),
        ..ProfileSettings::default()
    };
    let mut target = AppConfig::default();
    let theme_before = target.theme_id.clone();

    let report = profile.apply_to(&mut target, themes);

    assert_eq!(report.missing_theme.as_deref(), Some("gone"));
    assert_eq!(target.theme_id, theme_before);
    assert!((target.font_size - 20.0).abs() < f32::EPSILON);
}

#[test]
fn out_of_range_values_are_clamped() {
    let profile = ProfileSettings {
        sidebar_width: Some(f32::NAN),
        agent_dock_width: Some(10_000.0),
        terminal_height: Some(1.0),
        font_size: Some(500.0),
        editor_font_family: Some("   ".into()),
        ..ProfileSettings::default()
    };
    let mut target = AppConfig::default();
    let family = target.editor_font_family.clone();

    profile.apply_to(&mut target, themes);

    assert!((target.sidebar_width - crate::DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON);
    assert!((target.agent_dock_width - crate::MAX_AGENT_DOCK_WIDTH).abs() < f32::EPSILON);
    assert!((target.terminal_height - crate::MIN_TERMINAL_HEIGHT).abs() < f32::EPSILON);
    assert!((target.font_size - crate::MAX_FONT_SIZE).abs() < f32::EPSILON);
    assert_eq!(target.editor_font_family, family);
}

#[test]
fn an_empty_profile_changes_nothing() {
    let mut target = custom_config();
    let before = target.clone();
    ProfileSettings::default().apply_to(&mut target, themes);
    assert_eq!(target, before);
}

#[test]
fn later_changes_in_a_window_do_not_touch_the_profile() -> Result<(), ProfileError> {
    let mut profiles = WorkspaceProfiles::default();
    let mut window = custom_config();
    let id = profiles.create("Focus", ProfileSettings::capture(&window, false))?;
    let saved = profiles.get(&id).cloned();

    if let Some(profile) = profiles.get(&id) {
        profile.settings.apply_to(&mut window, themes);
    }
    window.font_size = 11.0;
    window.sidebar_visible = true;

    assert_eq!(profiles.get(&id).cloned(), saved);

    profiles.update(&id, ProfileSettings::capture(&window, false))?;
    let updated = profiles.get(&id).and_then(|p| p.settings.font_size);
    assert_eq!(updated, Some(11.0));
    Ok(())
}

#[test]
fn a_sibling_window_keeps_its_layout_but_adopts_shared_settings() {
    let profile = ProfileSettings::capture(&custom_config(), true);
    let mut switched = AppConfig::default();
    profile.apply_to(&mut switched, themes);

    // What `sync_shared_config` does in every other window.
    let sibling = AppConfig {
        sidebar_visible: true,
        ..AppConfig::default()
    };
    let mut synced = switched.clone();
    synced.preserve_window_layout(&sibling);

    assert!(synced.sidebar_visible);
    assert_eq!(synced.sidebar_position, sibling.sidebar_position);
    assert_eq!(synced.agent_dock_visible, sibling.agent_dock_visible);
    assert!((synced.terminal_height - sibling.terminal_height).abs() < f32::EPSILON);
    assert_eq!(synced.theme_id, "paper");
    assert!((synced.font_size - 17.0).abs() < f32::EPSILON);
}

#[test]
fn a_profile_never_contains_credentials_or_live_state() -> Result<(), toml::ser::Error> {
    let mut config = custom_config();
    config
        .git_profiles
        .push(crate::GitProfile::new("Work", "Jane", "jane@example.com"));
    config.remote.enabled = true;
    let text = toml::to_string(&ProfileSettings::capture(&config, true))?;
    for secret in [
        "jane@example.com",
        "Jane",
        "remote",
        "token",
        "git_profile",
        "env",
    ] {
        assert!(!text.contains(secret), "profile leaks {secret}: {text}");
    }
    Ok(())
}
