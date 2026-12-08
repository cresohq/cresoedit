use std::collections::BTreeMap;
use std::error::Error;

use proptest::prelude::*;
use serde::Deserialize;
use tempfile::tempdir;

use super::{KeyOverrides, split_for_saving};
use crate::AppConfig;

fn keys(list: &[&str]) -> Vec<String> {
    list.iter().map(|key| (*key).to_owned()).collect()
}

fn overrides(entries: &[(&str, &[&str])]) -> KeyOverrides {
    entries
        .iter()
        .map(|(id, list)| ((*id).to_owned(), keys(list)))
        .collect()
}

/// What a version with one key per action reads.
#[derive(Deserialize)]
struct OldConfig {
    keybindings: BTreeMap<String, String>,
}

/// Loads `body` as a whole `config.toml`.
fn load(body: &str) -> Result<AppConfig, Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    std::fs::write(&path, format!("schema_version = 1\n{body}"))?;
    Ok(AppConfig::load(&path)?)
}

/// Saves `config` and loads it again, returning the file too.
fn round_trip(config: &AppConfig) -> Result<(String, AppConfig), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    config.save_to(&path)?;
    let raw = std::fs::read_to_string(&path)?;
    Ok((raw, AppConfig::load(&path)?))
}

#[test]
fn old_single_strings_and_new_lists_are_read() -> Result<(), Box<dyn Error>> {
    let config = load(
        r#"keybindings = { quick_open = " cmd-k ", toggle_sidebar = "", zoom_in = ["cmd-=", "", "cmd-+", "cmd-="] }"#,
    )?;
    assert_eq!(
        config.keybindings,
        overrides(&[
            ("quick_open", &["cmd-k"]),
            ("toggle_sidebar", &[]),
            ("zoom_in", &["cmd-=", "cmd-+"]),
        ])
    );
    Ok(())
}

#[test]
fn several_keys_are_saved_so_a_single_key_reader_keeps_the_first() -> Result<(), Box<dyn Error>> {
    let config = AppConfig {
        keybindings: overrides(&[
            ("quick_open", &["cmd-t", "cmd-p", "cmd-e"]),
            ("save_file", &["cmd-s"]),
            ("toggle_sidebar", &[]),
        ]),
        ..AppConfig::default()
    };
    let (raw, loaded) = round_trip(&config)?;
    assert_eq!(loaded.keybindings, config.keybindings);
    assert!(
        raw.contains(
            r#"keybindings = { quick_open = "cmd-t", save_file = "cmd-s", toggle_sidebar = "" }"#
        ),
        "{raw}"
    );
    assert!(
        raw.contains(r#"extra_keybindings = { quick_open = ["cmd-p", "cmd-e"] }"#),
        "{raw}"
    );

    // What a version with one key per action reads from that file.
    let old: OldConfig = toml::from_str(&raw)?;
    assert_eq!(
        old.keybindings.get("quick_open").map(String::as_str),
        Some("cmd-t")
    );
    assert_eq!(
        old.keybindings.get("toggle_sidebar").map(String::as_str),
        Some("")
    );
    Ok(())
}

#[test]
fn single_keys_write_no_extra_table() -> Result<(), Box<dyn Error>> {
    let config = AppConfig {
        keybindings: overrides(&[("save_file", &["cmd-s"])]),
        ..AppConfig::default()
    };
    let (raw, _) = round_trip(&config)?;
    assert!(!raw.contains("extra_keybindings"), "{raw}");
    Ok(())
}

#[test]
fn extra_keys_follow_only_a_single_stored_key() -> Result<(), Box<dyn Error>> {
    // An older version changed `quick_open` and reset `zoom_in`; a list stays as written.
    let config = load(
        "keybindings = { quick_open = \"cmd-k\", fold = [\"cmd-1\", \"cmd-2\"], save_file = \"\" }\n\
         extra_keybindings = { quick_open = [\"cmd-p\", \"cmd-k\"], zoom_in = [\"cmd-=\"], fold = [\"cmd-3\"], save_file = [\"cmd-9\"] }",
    )?;
    assert_eq!(
        config.keybindings,
        overrides(&[
            ("fold", &["cmd-1", "cmd-2"]),
            ("quick_open", &["cmd-k", "cmd-p"]),
            ("save_file", &[]),
        ])
    );
    Ok(())
}

#[test]
fn a_malformed_extra_table_costs_only_the_extra_keys() -> Result<(), Box<dyn Error>> {
    let config = load(
        "theme_id = \"kept\"\nkeybindings = { quick_open = \"cmd-t\", fold = \"cmd-1\" }\n\
         extra_keybindings = { quick_open = 3 }",
    )?;
    assert_eq!(config.theme_id, "kept");
    assert_eq!(
        config.keybindings,
        overrides(&[("fold", &["cmd-1"]), ("quick_open", &["cmd-t"])])
    );
    // A single string is read like in `keybindings`.
    let config = load(
        "keybindings = { quick_open = \"cmd-t\" }\nextra_keybindings = { quick_open = \"cmd-e\" }",
    )?;
    assert_eq!(
        config.keybindings,
        overrides(&[("quick_open", &["cmd-t", "cmd-e"])])
    );
    Ok(())
}

proptest! {
    #[test]
    fn saving_splits_and_merging_restores_any_key_lists(
        entries in prop::collection::btree_map(
            "[a-z_]{1,8}",
            prop::collection::vec("(cmd|ctrl|alt)-[a-z0-9]", 0..4),
            0..6,
        ),
    ) {
        let original: KeyOverrides = entries
            .into_iter()
            .map(|(id, list)| (id, super::cleaned(list)))
            .collect();
        let (first, extra) = split_for_saving(&original);
        let mut restored: KeyOverrides = first
            .iter()
            .map(|(id, key)| ((*id).to_owned(), super::cleaned([(*key).to_owned()])))
            .collect();
        let extra = super::ExtraKeys {
            extra_keybindings: extra
                .into_iter()
                .map(|(id, more)| (id.to_owned(), super::StoredKeys::Many(more.to_vec())))
                .collect(),
        };
        super::merge_extra(&mut restored, extra);
        prop_assert_eq!(restored, original);
    }
}
