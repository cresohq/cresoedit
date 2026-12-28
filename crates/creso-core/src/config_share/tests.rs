use std::collections::BTreeMap;
use std::error::Error;

use proptest::strategy::Strategy as _;

use super::{DONT_SHARE_BANNER, SHARE_BANNER};
use crate::{AppConfig, GitProfile, SCHEMA_VERSION};

#[test]
fn autosave_timing_is_independent_of_the_switch() -> Result<(), Box<dyn Error>> {
    use crate::AutosaveTiming;
    let mut config: AppConfig = toml::from_str("autosave = false")?;
    assert_eq!(config.autosave_timing, AutosaveTiming::Immediate);
    for mode in [AutosaveTiming::AfterDelay, AutosaveTiming::FocusLoss] {
        config.autosave_timing = mode;
        let loaded: AppConfig = toml::from_str(&config.render_shareable_toml()?)?;
        assert_eq!(loaded.autosave_timing, mode);
        assert!(!loaded.autosave);
    }
    Ok(())
}

#[test]
fn render_toml_keeps_share_block_before_dont_share() -> Result<(), Box<dyn Error>> {
    assert!(!AppConfig::default().indent_with_tabs);
    assert!(!AppConfig::default().extension_editor_recovery);
    let mut cfg = AppConfig {
        indent_with_tabs: true,
        extension_editor_recovery: true,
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
    assert!(share.contains("routines_enabled = true"));
    assert!(share.contains("handoff_changed_files = true"));
    assert!(share.contains("extension_editor_recovery = true"));
    assert!(share.contains("indent_with_tabs = true"));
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
    assert!(loaded.extension_editor_recovery);
    assert!(loaded.indent_with_tabs);
    assert!((loaded.font_size - cfg.font_size).abs() < f32::EPSILON);
    assert!((loaded.sidebar_width - cfg.sidebar_width).abs() < f32::EPSILON);
    assert!((loaded.ui_scale - cfg.ui_scale).abs() < f32::EPSILON);
    assert_eq!(loaded.git_profiles, cfg.git_profiles);
    assert_eq!(loaded.git_profile_bindings, cfg.git_profile_bindings);
    assert_eq!(loaded.prompt_skills, cfg.prompt_skills);
    assert_eq!(loaded.git, cfg.git);
    assert_eq!(loaded.status_bar, cfg.status_bar);
    assert!(loaded.routines_enabled);
    assert!(loaded.handoff_changed_files);
    assert!(loaded.onboarding_completed);
    Ok(())
}

#[test]
fn render_shareable_toml_omits_identities_and_paths() -> Result<(), Box<dyn Error>> {
    let mut cfg = AppConfig {
        theme_id: "creso-daylight".into(),
        soft_wrap: true,
        show_whitespace: true,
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
    assert!(shareable.contains("show_whitespace = true"));
    assert!(shareable.contains("app_icon = \"creso-sand\""));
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

#[test]
fn local_history_settings_are_shared_and_round_trip() -> Result<(), Box<dyn Error>> {
    let mut cfg = AppConfig::default();
    cfg.local_history.enabled = false;
    cfg.local_history.keep_days = 30;
    cfg.local_history.max_size_mb = 1024;
    let shareable = cfg.render_shareable_toml()?;
    assert!(
        shareable.contains("local_history = {"),
        "local_history must be in the share block: {shareable}"
    );
    let loaded: AppConfig = toml::from_str(&cfg.render_toml()?)?;
    assert_eq!(loaded.local_history, cfg.local_history);
    let partial: AppConfig = toml::from_str("local_history = { enabled = false }")?;
    assert!(!partial.local_history.enabled);
    assert_eq!(partial.local_history.keep_days, 14);
    Ok(())
}

#[test]
fn f32_settings_are_written_in_their_shortest_form() -> Result<(), Box<dyn Error>> {
    let cfg = AppConfig {
        ui_scale: 1.1,
        font_size: 13.5,
        sidebar_width: 300.0,
        ..AppConfig::default()
    };
    let rendered = cfg.render_toml()?;
    assert!(rendered.contains("ui_scale = 1.1\n"), "{rendered}");
    assert!(rendered.contains("font_size = 13.5"), "{rendered}");
    assert!(rendered.contains("sidebar_width = 300.0\n"), "{rendered}");
    assert!(!rendered.contains("1.100000023841858"), "{rendered}");

    let loaded: AppConfig = toml::from_str(&rendered)?;
    assert_eq!(loaded.ui_scale.to_bits(), cfg.ui_scale.to_bits());
    assert_eq!(loaded.font_size.to_bits(), cfg.font_size.to_bits());
    assert_eq!(loaded.sidebar_width.to_bits(), cfg.sidebar_width.to_bits());
    Ok(())
}

#[test]
fn floats_that_are_not_an_f32_stay_unchanged() {
    let precise = 0.1_f64;
    assert_eq!(
        super::shortest_f32_form(precise).to_bits(),
        precise.to_bits()
    );
    assert!(super::shortest_f32_form(f64::NAN).is_nan());
    assert_eq!(super::shortest_f32_form(f64::from(1.1_f32)), 1.1);
}

/// Saves `cfg` to a fresh file and loads it back, failing on any notice (ignored keys, reset).
fn save_and_reload(cfg: &AppConfig) -> Result<AppConfig, Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    cfg.save_to(&path)?;
    let loaded = AppConfig::load_checked(&path)?;
    if let Some(notice) = loaded.notice {
        return Err(format!("unexpected notice {notice:?} for:\n{}", cfg.render_toml()?).into());
    }
    Ok(loaded.config)
}

#[test]
fn quoted_map_keys_survive_a_save() -> Result<(), Box<dyn Error>> {
    // A hand-edited config.toml with keys that are only valid quoted (issue #232).
    let raw = r#"
keybindings = { "my.action" = "cmd-k", "my action" = ["cmd-j", "cmd-l"], "ext:cmd" = "cmd-m", 'say "hi"' = "cmd-h" }
prompt_skills = { "team.review" = "check the diff", "a\\b" = "backslash" }
"#;
    let cfg: AppConfig = toml::from_str(raw)?;
    assert_eq!(cfg.keybindings.len(), 4);
    assert_eq!(cfg.prompt_skills.iter().count(), 2);

    let shareable = cfg.render_shareable_toml()?;
    assert!(
        shareable.contains(r#""my.action" = "cmd-k""#),
        "{shareable}"
    );
    assert!(shareable.contains(r#""ext:cmd" = "cmd-m""#), "{shareable}");
    assert!(
        shareable.contains(r#""say \"hi\"" = "cmd-h""#),
        "{shareable}"
    );
    assert!(
        shareable.contains(r#""team.review" = "check the diff""#),
        "{shareable}"
    );

    let loaded = save_and_reload(&cfg)?;
    assert_eq!(loaded.keybindings, cfg.keybindings);
    assert_eq!(loaded.prompt_skills, cfg.prompt_skills);
    Ok(())
}

#[test]
fn bare_keys_stay_unquoted() {
    assert_eq!(super::toml_key("editor_save-all2"), "editor_save-all2");
    assert_eq!(super::toml_key(""), r#""""#);
    assert_eq!(super::toml_key("a.b"), r#""a.b""#);
    assert_eq!(
        super::toml_key("tab\there\u{1}\u{7f}"),
        r#""tab\there\u0001\u007F""#
    );
}

#[test]
fn a_repeated_key_reloads_once() -> Result<(), Box<dyn Error>> {
    // The minimal failing input of issue #285: loading keeps each key of an action once.
    let cfg = AppConfig {
        keybindings: BTreeMap::from([(String::new(), vec!["y-s".into(), "y-s".into()])]),
        ..AppConfig::default()
    };
    let loaded = save_and_reload(&cfg)?;
    assert_eq!(
        loaded.keybindings,
        BTreeMap::from([(String::new(), vec!["y-s".to_owned()])])
    );
    Ok(())
}

/// `keys` without repeats, in their order. Loading drops a repeated key of an action on purpose
/// (see `config::keybindings`), so a round trip only keeps lists without one.
fn distinct_in_order(keys: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(keys.len());
    for key in keys {
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

proptest::proptest! {
    #[test]
    fn arbitrary_map_keys_round_trip(
        keys in proptest::collection::btree_map(
            proptest::prelude::any::<String>(),
            proptest::collection::vec("[a-z]{1,3}-[a-z]", 0..3).prop_map(distinct_in_order),
            0..4,
        ),
    ) {
        let cfg = AppConfig {
            keybindings: keys.into_iter().collect(),
            ..AppConfig::default()
        };
        let loaded = save_and_reload(&cfg).map_err(|err| {
            proptest::test_runner::TestCaseError::fail(err.to_string())
        })?;
        proptest::prop_assert_eq!(loaded.keybindings, cfg.keybindings);
    }
}

#[test]
fn local_formatter_choices_stay_in_the_dont_share_block() -> Result<(), Box<dyn Error>> {
    use crate::formatter::LocalFormatterChoice;

    let mut cfg = AppConfig::default();
    assert!(!cfg.render_toml()?.contains("local_formatters"));
    cfg.local_formatters
        .insert("/Users/ada/clone".into(), LocalFormatterChoice::Allow);
    cfg.local_formatters
        .insert("/tmp/untrusted".into(), LocalFormatterChoice::Deny);

    let rendered = cfg.render_toml()?;
    let dont_at = rendered
        .find(DONT_SHARE_BANNER)
        .ok_or("missing don't-share banner")?;
    assert!(!rendered[..dont_at].contains("/Users/ada/clone"));
    assert!(rendered[dont_at..].contains("/Users/ada/clone"));
    assert!(!cfg.render_shareable_toml()?.contains("local_formatters"));

    let loaded: AppConfig = toml::from_str(&rendered)?;
    assert_eq!(loaded.local_formatters, cfg.local_formatters);
    Ok(())
}

#[test]
fn hidden_extension_status_items_stay_local_and_survive_a_reload() -> Result<(), Box<dyn Error>> {
    let mut cfg = AppConfig::default();
    assert!(!cfg.render_toml()?.contains("extension_status_hidden"));
    cfg.set_extension_status_hidden("/Users/ada/app", "creso.github-stars/stars", true);

    let rendered = cfg.render_toml()?;
    let dont_at = rendered
        .find(DONT_SHARE_BANNER)
        .ok_or("missing don't-share banner")?;
    assert!(rendered[dont_at..].contains("/Users/ada/app"));
    assert!(
        !cfg.render_shareable_toml()?
            .contains("extension_status_hidden")
    );

    let loaded: AppConfig = toml::from_str(&rendered)?;
    assert_eq!(loaded.extension_status_hidden, cfg.extension_status_hidden);
    Ok(())
}

#[test]
fn declined_watch_helpers_stay_local_and_survive_a_reload() -> Result<(), Box<dyn Error>> {
    let mut cfg = AppConfig::default();
    assert!(!cfg.render_toml()?.contains("remote_helper_declined"));
    cfg.decline_remote_helper("devbox");

    let rendered = cfg.render_toml()?;
    let dont_at = rendered
        .find(DONT_SHARE_BANNER)
        .ok_or("missing don't-share banner")?;
    assert!(rendered[dont_at..].contains("remote_helper_declined"));
    assert!(
        !cfg.render_shareable_toml()?
            .contains("remote_helper_declined")
    );

    let loaded = save_and_reload(&cfg)?;
    assert!(
        loaded
            .remote_helper_declined
            .iter()
            .any(|host| host == "devbox")
    );
    assert!(
        !loaded
            .remote_helper_declined
            .iter()
            .any(|host| host == "other")
    );
    Ok(())
}

#[test]
fn no_default_config_key_is_dropped_on_save() -> Result<(), Box<dyn Error>> {
    let cfg = AppConfig::default();
    let plain: toml::Table = toml::from_str(&toml::to_string(&cfg)?)?;
    let rendered: toml::Table = toml::from_str(&cfg.render_toml()?)?;
    // Empty lists and maps may be left out; reloading fills them back in by default.
    let missing: Vec<&String> = plain
        .iter()
        .filter(|(key, value)| !rendered.contains_key(*key) && !is_empty_collection(value))
        .map(|(key, _)| key)
        .collect();
    assert!(missing.is_empty(), "keys dropped on save: {missing:?}");
    Ok(())
}

#[test]
fn cresoedit_mcp_server_defaults_on_and_round_trips_as_shareable() -> Result<(), Box<dyn Error>> {
    assert!(AppConfig::default().cresoedit_mcp_server);
    let cfg = AppConfig {
        cresoedit_mcp_server: false,
        ..AppConfig::default()
    };
    assert!(
        cfg.render_shareable_toml()?
            .contains("cresoedit_mcp_server = false")
    );
    let loaded = save_and_reload(&cfg)?;
    assert!(!loaded.cresoedit_mcp_server);
    Ok(())
}

fn is_empty_collection(value: &toml::Value) -> bool {
    match value {
        toml::Value::Array(items) => items.is_empty(),
        toml::Value::Table(table) => table.is_empty(),
        _ => false,
    }
}

#[test]
fn handoff_changed_files_defaults_on_and_round_trips_off() -> Result<(), Box<dyn Error>> {
    let missing: AppConfig = toml::from_str("")?;
    assert!(missing.handoff_changed_files);
    let cfg = AppConfig {
        handoff_changed_files: false,
        ..AppConfig::default()
    };
    let loaded: AppConfig = toml::from_str(&cfg.render_toml()?)?;
    assert!(!loaded.handoff_changed_files);
    Ok(())
}

#[test]
fn voice_speed_round_trips_and_is_clamped() -> Result<(), Box<dyn Error>> {
    let missing: AppConfig = toml::from_str("")?;
    assert_eq!(missing.voice_speed, 100);
    let cfg = AppConfig {
        voice_speed: 125,
        ..AppConfig::default()
    };
    let mut loaded: AppConfig = toml::from_str(&cfg.render_toml()?)?;
    assert_eq!(loaded.voice_speed, 125);
    for (written, used) in [(0, 50), (900, 200)] {
        loaded.voice_speed = written;
        loaded.clamp_values();
        assert_eq!(loaded.voice_speed, used);
    }
    Ok(())
}

#[test]
fn read_aloud_defaults_off_and_round_trips_on() -> Result<(), Box<dyn Error>> {
    let missing: AppConfig = toml::from_str("")?;
    assert!(!missing.read_aloud);
    let cfg = AppConfig {
        read_aloud: true,
        ..AppConfig::default()
    };
    let loaded: AppConfig = toml::from_str(&cfg.render_toml()?)?;
    assert!(loaded.read_aloud);
    Ok(())
}

#[test]
fn agent_message_times_default_on_and_round_trip_off() -> Result<(), Box<dyn Error>> {
    let missing: AppConfig = toml::from_str("")?;
    assert!(missing.agent_message_times);
    let cfg = AppConfig {
        agent_message_times: false,
        ..AppConfig::default()
    };
    let loaded: AppConfig = toml::from_str(&cfg.render_toml()?)?;
    assert!(!loaded.agent_message_times);
    Ok(())
}

#[test]
fn agent_delegation_stays_local_and_survives_a_reload() -> Result<(), Box<dyn Error>> {
    let mut cfg = AppConfig::default();
    cfg.agent_delegation.enabled = true;
    let mut target = crate::agent_delegation::DelegationTarget::new("cursor", Some("work"));
    target.roles = vec![String::from("review")];
    cfg.agent_delegation.add_target(target);

    let rendered = cfg.render_toml()?;
    let dont_at = rendered
        .find(DONT_SHARE_BANNER)
        .ok_or("missing don't-share banner")?;
    assert!(rendered[dont_at..].contains("agent_delegation"));
    assert!(!cfg.render_shareable_toml()?.contains("agent_delegation"));

    let loaded = save_and_reload(&cfg)?;
    assert_eq!(loaded.agent_delegation, cfg.agent_delegation);
    Ok(())
}
