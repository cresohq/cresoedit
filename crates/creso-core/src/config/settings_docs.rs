//! Keeps the settings reference of the user documentation (`docs/user/settings.md`) in step with
//! `config.toml`: every key CresoEdit writes has a row with its default, and every row names a
//! real key.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use super::{AppConfig, KeymapPreset};

/// The settings reference.
const SETTINGS_DOC: &str = include_str!("../../../../docs/user/settings.md");

/// Tables whose keys are settings of their own, documented as `table.key`.
const STRUCT_TABLES: &[&str] = &[
    "ai_workspace",
    "terminal",
    "status_bar",
    "git",
    "local_history",
    "remote",
    "agent_delegation",
    "chat_tips",
];

/// Tables keyed by user data (action ids, folders, names), documented as one key.
const MAP_TABLES: &[&str] = &[
    "keybindings",
    "extra_keybindings",
    "git_profile_bindings",
    "git_panel_workspaces",
    "formatters",
    "local_formatters",
    "extension_status_hidden",
    "extension_settings",
    "prompt_skills",
];

/// Keys that are internal state, not settings a user changes.
const UNDOCUMENTED: &[&str] = &["git_panel_workspaces"];

/// A config with every setting that is only written when it differs from its default.
fn populated() -> AppConfig {
    let mut config = AppConfig {
        keymap_preset: KeymapPreset::Emacs,
        speech_locale: Some(String::from("en-US")),
        voice: Some(String::from("ryan")),
        remote_helper_declined: vec![String::from("host")],
        chat_tips: crate::chat_tips::ChatTipsProgress {
            last_day: String::from("2026-12-23"),
            seen: vec![String::from("theme")],
        },
        ..AppConfig::default()
    };
    config.remote.smart_connect = Some(false);
    config.remote.smart_connect_relay = String::from("https://relay.example.com");
    config.keybindings.insert(
        String::from("quick_open"),
        vec![String::from("cmd-t"), String::from("cmd-p")],
    );
    config
        .extension_decorations_hidden
        .insert(String::from("ext/set"));
    config
        .formatters
        .insert(String::from("rust"), String::from("builtin"));
    config.local_formatters.insert(
        String::from("/project"),
        crate::formatter::LocalFormatterChoice::Allow,
    );
    config.extension_status_hidden.insert(
        String::from("/project"),
        BTreeSet::from([String::from("ext/view")]),
    );
    config
        .user_mcp_servers
        .push(crate::user_mcp::UserMcpServer {
            key: String::from("db"),
            command: String::from("db-mcp"),
            args: Vec::new(),
            env: Vec::new(),
            enabled: true,
            project: None,
        });
    let _ = config
        .prompt_skills
        .save("review", String::from("Review it"), None);
    config
        .extension_settings
        .set_mcp_enabled("ext", "server", true);
    config
}

/// Every documented key of `config` as written to `config.toml`, with its value.
fn written_keys(config: &AppConfig) -> Result<BTreeMap<String, toml::Value>, Box<dyn Error>> {
    let table: toml::Table = toml::from_str(&config.render_toml()?)?;
    let mut keys = BTreeMap::new();
    for (key, value) in table {
        if let toml::Value::Table(inner) = &value {
            if STRUCT_TABLES.contains(&key.as_str()) {
                for (field, value) in inner {
                    keys.insert(format!("{key}.{field}"), value.clone());
                }
                continue;
            }
            assert!(
                MAP_TABLES.contains(&key.as_str()),
                "`{key}` is a new table in config.toml: add it to STRUCT_TABLES or MAP_TABLES"
            );
        }
        keys.insert(key, value);
    }
    Ok(keys)
}

/// `key → default cell` of every row of the settings reference that starts with a key.
fn documented_rows() -> BTreeMap<&'static str, &'static str> {
    SETTINGS_DOC
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("| `")?;
            let (key, rest) = rest.split_once('`')?;
            let default = rest.trim_start().strip_prefix('|')?.split('|').next()?;
            Some((key, default.trim()))
        })
        .collect()
}

#[test]
fn every_written_setting_is_documented_with_its_default() -> Result<(), Box<dyn Error>> {
    let rows = documented_rows();
    let defaults = written_keys(&AppConfig::default())?;
    let mut missing = Vec::new();
    let mut wrong_defaults = Vec::new();
    for key in written_keys(&populated())?.keys() {
        if UNDOCUMENTED.contains(&key.as_str()) {
            continue;
        }
        let Some(cell) = rows.get(key.as_str()) else {
            missing.push(key.clone());
            continue;
        };
        match defaults.get(key) {
            // Tables keyed by user data start empty; the row says so in words.
            Some(_) if MAP_TABLES.contains(&key.as_str()) => {}
            Some(value) => {
                let expected = format!("`{value}`");
                if *cell != expected {
                    wrong_defaults.push(format!("{key}: documented {cell}, default {expected}"));
                }
            }
            // Left out of the file while it has its default: `none` for empty collections, or
            // the default value.
            None => {
                if *cell != "none" && !(cell.starts_with('`') && cell.ends_with('`')) {
                    wrong_defaults.push(format!("{key}: document `none` or the default value"));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "docs/user/settings.md has no row for {missing:?} (or add internal keys to UNDOCUMENTED)"
    );
    assert!(wrong_defaults.is_empty(), "{wrong_defaults:#?}");
    Ok(())
}

#[test]
fn every_documented_setting_exists() -> Result<(), Box<dyn Error>> {
    let written = written_keys(&populated())?;
    let stale: Vec<&str> = documented_rows()
        .into_keys()
        .filter(|key| !written.contains_key(*key))
        .collect();
    assert!(
        stale.is_empty(),
        "docs/user/settings.md documents keys config.toml does not have: {stale:?}"
    );
    Ok(())
}
