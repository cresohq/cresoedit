use std::collections::BTreeSet;
use std::error::Error;

use serde_json::{Value, json};

use super::{
    INTERNAL_KEYS, KeyAccess, OTHER_CHANGE_KEYS, PROTECTED_KEYS, SECTIONS, change_setting,
    key_access, read_settings, setting_value, values_match,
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
