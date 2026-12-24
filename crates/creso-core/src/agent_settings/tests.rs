use std::collections::BTreeSet;
use std::error::Error;

use serde_json::{Value, json};

use super::{
    INTERNAL_KEYS, KeyAccess, OTHER_CHANGE_KEYS, PROTECTED_KEYS, SECTIONS, change_setting,
    key_access, read_settings, setting_key, setting_value, values_match,
};
use crate::AppConfig;

#[test]
fn every_config_key_is_classified_exactly_once() -> Result<(), Box<dyn Error>> {
    let mut seen = BTreeSet::new();
    let lists = SECTIONS
        .iter()
        .flat_map(|section| section.keys.iter().copied())
        .chain(PROTECTED_KEYS.iter().copied())
        .chain(OTHER_CHANGE_KEYS.iter().map(|(key, _)| *key))
        .chain(INTERNAL_KEYS.iter().copied());
    for key in lists {
        assert!(seen.insert(key), "`{key}` is classified twice");
    }
    let tree = serde_json::to_value(AppConfig::default())?;
    for key in tree.as_object().map(|map| map.keys()).into_iter().flatten() {
        assert!(seen.contains(key.as_str()), "`{key}` is not classified");
    }
    Ok(())
}

#[test]
fn the_blocklist_covers_the_security_sensitive_areas() {
    for key in [
        "remote",
        "remote.enabled",
        "git_profiles",
        "git_profile_bindings",
        "user_mcp_servers",
        "agent_delegation",
        "auto_check_updates",
        "auto_check_extension_updates",
        "auto_update_agent_clis",
        "cresoedit_mcp_server",
        "agent_setup_changes",
        "agent_setup_mcp_servers",
        "terminal_shell",
        "local_formatters",
    ] {
        assert_eq!(key_access(key), KeyAccess::Protected, "{key}");
        assert!(setting_value(&AppConfig::default(), key).is_none());
    }
    assert!(matches!(
        key_access("keybindings"),
        KeyAccess::OtherChange(_)
    ));
    assert_eq!(key_access("sidebar_width"), KeyAccess::Unknown);
    assert_eq!(key_access("terminal.font_size"), KeyAccess::Allowed);
}

#[test]
fn reading_leaves_out_protected_and_internal_keys() -> Result<(), Box<dyn Error>> {
    let config = AppConfig::default();
    let all = read_settings(&config, None, &[])?;
    let text = all.to_string();
    for key in PROTECTED_KEYS.iter().chain(INTERNAL_KEYS) {
        assert!(!text.contains(&format!("\"{key}\"")), "{key} leaked");
    }
    assert_eq!(all.pointer("/editor/tab_size"), Some(&json!(4)));

    let editor = read_settings(&config, Some("editor"), &[])?;
    assert!(editor.get("appearance").is_none());
    assert!(read_settings(&config, Some("nope"), &[]).is_err());

    let keys = read_settings(
        &config,
        None,
        &[String::from("terminal.font_size"), String::from("remote")],
    )?;
    let key = |name: &str| keys.get("keys").and_then(|keys| keys.get(name));
    assert!(key("terminal.font_size").is_some_and(Value::is_number));
    assert!(
        key("remote")
            .and_then(Value::as_str)
            .is_some_and(|text| text.contains("protected"))
    );
    Ok(())
}

#[test]
fn a_valid_change_is_applied_and_keeps_everything_else() -> Result<(), Box<dyn Error>> {
    let mut config = AppConfig::default();
    config.keybindings.insert(
        String::from("quick_open"),
        vec![String::from("cmd-t"), String::from("cmd-p")],
    );
    config.github_stars_hidden.insert(String::from("x"));
    let next = change_setting(&config, "tab_size", &json!(2))?;
    assert_eq!(next.tab_size, 2);
    assert_eq!(next.keybindings, config.keybindings);
    assert_eq!(next.github_stars_hidden, config.github_stars_hidden);

    let next = change_setting(&config, "terminal.font_size", &json!(15))?;
    assert!((next.terminal.font_size - 15.0).abs() < f32::EPSILON);
    let next = change_setting(&config, "font_size", &json!(16.5))?;
    assert!((next.font_size - 16.5).abs() < f32::EPSILON);
    let next = change_setting(&config, "speech_locale", &json!("de-DE"))?;
    assert_eq!(next.speech_locale.as_deref(), Some("de-DE"));
    let next = change_setting(&config, "formatters", &json!({"rust": "builtin"}))?;
    assert_eq!(
        next.formatters.get("rust").map(String::as_str),
        Some("builtin")
    );
    Ok(())
}

#[test]
fn invalid_changes_are_refused_with_a_reason() {
    let config = AppConfig::default();
    let refused = |key: &str, value: serde_json::Value| {
        change_setting(&config, key, &value)
            .err()
            .unwrap_or_default()
    };
    assert!(refused("tab_size", json!("two")).contains("Invalid value"));
    assert!(refused("tab_size", json!(99)).contains("range"));
    assert!(refused("font_size", json!(100)).contains("range"));
    assert!(refused("terminal.fontsize", json!(12)).contains("does not name"));
    assert!(refused("find_mode", json!("sideways")).contains("Invalid value"));
    assert!(refused("remote", json!({})).contains("protected"));
    assert!(refused("cresoedit_mcp_server", json!(false)).contains("protected"));
    assert!(refused("keybindings", json!({})).contains("keybinding"));
    assert!(refused("ui_scale", json!(1.2)).contains("not a setting"));
    assert!(refused("no_such_key", json!(1)).contains("not a setting"));
}

#[test]
fn numbers_match_by_value() {
    assert!(values_match(&json!(14), &json!(14.0)));
    assert!(values_match(
        &json!({"a": [1, 2.0]}),
        &json!({"a": [1.0, 2]})
    ));
    assert!(!values_match(&json!(14), &json!(15)));
    assert!(!values_match(&json!({"a": 1}), &json!({"a": 1, "b": 2})));
}

#[test]
fn a_leading_section_id_is_dropped_from_setting_keys() -> Result<(), Box<dyn Error>> {
    assert_eq!(setting_key("font.font_size"), "font_size");
    assert_eq!(setting_key("editor.soft_wrap"), "soft_wrap");
    assert_eq!(setting_key("soft_wrap"), "soft_wrap");
    // `git` and `terminal` are also settings with nested values.
    assert_eq!(setting_key("terminal.font_size"), "terminal.font_size");
    assert_eq!(setting_key("git.inline_blame"), "git.inline_blame");
    assert_eq!(setting_key("git.git.inline_blame"), "git.inline_blame");
    assert_eq!(
        setting_key("git.github_post_agent_reviews"),
        "github_post_agent_reviews"
    );
    assert_eq!(setting_key("terminal.terminal_shell"), "terminal_shell");
    // Not a section id, or not followed by a key of that section: left as it is.
    assert_eq!(setting_key("fonts.font_size"), "fonts.font_size");
    assert_eq!(setting_key("editor.font_size"), "editor.font_size");
    assert_eq!(
        setting_key("editor.appearance.theme_id"),
        "editor.appearance.theme_id"
    );
    for key in [
        "font.font_size",
        "git.git.git.inline_blame",
        "terminal.terminal.font_size",
        "editor.appearance.theme_id",
        "agents.agent_setup_changes",
    ] {
        let once = setting_key(key);
        assert_eq!(setting_key(once), once, "`{key}`");
    }

    let config = AppConfig::default();
    let next = change_setting(&config, "font.font_size", &json!(16))?;
    assert!((next.font_size - 16.0).abs() < f32::EPSILON);
    let next = change_setting(&config, "editor.soft_wrap", &json!(!config.soft_wrap))?;
    assert_eq!(next.soft_wrap, !config.soft_wrap);
    assert_eq!(
        setting_value(&next, "editor.soft_wrap"),
        Some(json!(!config.soft_wrap))
    );
    let read = read_settings(&config, None, &[String::from("font.font_size")])?;
    assert_eq!(
        read.pointer("/keys/font.font_size"),
        Some(&json!(config.font_size))
    );
    Ok(())
}

#[test]
fn a_section_prefix_does_not_unlock_protected_keys() {
    let config = AppConfig::default();
    for key in [
        "agents.agent_setup_changes",
        "application.auto_check_updates",
        "terminal.terminal_shell",
        "git.git_profiles",
    ] {
        let refused = change_setting(&config, key, &json!(true)).err();
        assert!(
            refused
                .as_deref()
                .is_some_and(|text| text.contains("is protected")),
            "`{key}`: {refused:?}"
        );
    }
}

#[test]
fn unknown_keys_name_the_closest_settings() {
    let config = AppConfig::default();
    let unknown = |key: &str| change_setting(&config, key, &json!(true)).err();
    let typo = unknown("editor.softwrap");
    assert!(
        typo.as_deref()
            .is_some_and(|text| text.contains("Did you mean `soft_wrap`")
                && text.contains("not `font.font_size`")),
        "{typo:?}"
    );
    assert!(
        typo.as_deref()
            .is_some_and(|text| text.starts_with("`editor.softwrap` is not")),
        "{typo:?}"
    );
    let wrong_section = unknown("editor.font_size");
    assert!(
        wrong_section.as_deref().is_some_and(|text| {
            text.starts_with("`editor.font_size` is not") && text.contains("`font_size`")
        }),
        "{wrong_section:?}"
    );
    let nested = unknown("editor.appearance.theme_id");
    assert!(nested.is_some(), "{nested:?}");
    let far = unknown("editor.zzzzzzzzzz");
    assert!(
        far.as_deref()
            .is_some_and(|text| !text.contains("Did you mean") && text.contains("get_settings")),
        "{far:?}"
    );
}
