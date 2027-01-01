use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;

use super::{ConfigNotice, LoadedConfig};
use crate::config::{
    AppConfig, FileDisplay, GitProfile, MAX_FONT_SIZE, SidebarPosition, StatusBarItems,
};
use crate::remote_settings::DEFAULT_REMOTE_PORT;

const VALID_SETTINGS: &str = r#"
schema_version = 1
theme_id = "one-dark"
onboarding_completed = true
keybindings = { quick_open = "cmd-t" }
git_profiles = [{ id = "work", label = "Work", name = "Ada", email = "ada@example.com" }]
remote = { enabled = true, port = 5000, public_url = "https://example.com" }
"#;

fn write_config(dir: &Path, extra: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = dir.join("config.toml");
    fs::write(&path, format!("{VALID_SETTINGS}{extra}"))?;
    Ok(path)
}

fn ignored_keys(loaded: &LoadedConfig) -> Vec<String> {
    match &loaded.notice {
        Some(ConfigNotice::IgnoredKeys(keys)) => keys.clone(),
        _ => Vec::new(),
    }
}

fn backups(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    Ok(fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("config-recovery")
        })
        .map(|entry| entry.path())
        .collect())
}

fn assert_valid_settings_kept(config: &AppConfig) {
    assert_eq!(config.theme_id, "one-dark");
    assert!(config.onboarding_completed);
    assert_eq!(
        config.keybindings.get("quick_open"),
        Some(&vec![String::from("cmd-t")])
    );
    assert_eq!(config.git_profiles.len(), 1);
    assert!(config.remote.enabled);
    assert_eq!(config.remote.public_url, "https://example.com");
}

#[test]
fn a_valid_file_has_no_notice() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = write_config(dir.path(), "")?;
    let loaded = AppConfig::load_checked(&path)?;
    assert_eq!(loaded.notice, None);
    assert_valid_settings_kept(&loaded.config);
    assert_eq!(loaded.config.remote.port, 5000);
    Ok(())
}

#[test]
fn defaults_survive_the_value_by_value_read() {
    let (config, ignored) = super::salvage(toml::Table::new());
    assert_eq!(config, AppConfig::of_a_file());
    assert_eq!(ignored, Vec::<String>::new());
}

#[test]
fn an_unknown_enum_variant_falls_back_and_keeps_every_other_setting() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = write_config(dir.path(), "sidebar_position = \"middle\"\n")?;
    let loaded = AppConfig::load_or_default(&path);
    assert_eq!(ignored_keys(&loaded), ["sidebar_position"]);
    assert_eq!(loaded.config.sidebar_position, SidebarPosition::default());
    assert_valid_settings_kept(&loaded.config);
    assert_eq!(backups(dir.path())?, Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn wrong_types_fall_back_one_by_one() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = write_config(
        dir.path(),
        "font_size = \"big\"\ntab_size = -2\nminimap = 1\n[status_bar]\nzoom_level = true\ntheme = \"yes\"\n",
    )?;
    let loaded = AppConfig::load_checked(&path)?;
    assert_eq!(
        ignored_keys(&loaded),
        ["font_size", "minimap", "status_bar.theme", "tab_size"]
    );
    let defaults = AppConfig::default();
    assert!((loaded.config.font_size - defaults.font_size).abs() < f32::EPSILON);
    assert_eq!(loaded.config.tab_size, defaults.tab_size);
    assert_eq!(loaded.config.minimap, defaults.minimap);
    assert_eq!(
        loaded.config.status_bar,
        StatusBarItems {
            zoom_level: true,
            ..StatusBarItems::default()
        }
    );
    assert_valid_settings_kept(&loaded.config);
    Ok(())
}

#[test]
fn an_invalid_value_in_a_nested_table_keeps_the_rest_of_the_table() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        "schema_version = 1\ntheme_id = \"one-dark\"\n[remote]\nenabled = true\nport = 70000\nbind_mode = \"mars\"\npublic_url = \"https://example.com\"\n",
    )?;
    let loaded = AppConfig::load_checked(&path)?;
    assert_eq!(ignored_keys(&loaded), ["remote.bind_mode", "remote.port"]);
    assert!(loaded.config.remote.enabled);
    assert_eq!(loaded.config.remote.port, DEFAULT_REMOTE_PORT);
    assert_eq!(loaded.config.remote.public_url, "https://example.com");
    assert_eq!(loaded.config.theme_id, "one-dark");
    Ok(())
}

#[test]
fn an_invalid_list_entry_drops_only_that_entry() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        r#"
schema_version = 1
git_profiles = [
  { id = "work", label = "Work", name = "Ada", email = "ada@example.com" },
  { id = "broken", label = "Broken" },
  { id = "home", label = "Home", name = "Ada", email = "ada@home.example" },
]
git_profile_bindings = { "/repo" = "work", "/other" = 3 }
"#,
    )?;
    let loaded = AppConfig::load_checked(&path)?;
    assert_eq!(
        ignored_keys(&loaded),
        ["git_profile_bindings./other", "git_profiles[1]"]
    );
    let ids: Vec<&str> = loaded
        .config
        .git_profiles
        .iter()
        .map(|profile: &GitProfile| profile.id.as_str())
        .collect();
    assert_eq!(ids, ["work", "home"]);
    assert_eq!(
        loaded
            .config
            .git_profile_bindings
            .get("/repo")
            .map(String::as_str),
        Some("work")
    );
    Ok(())
}

#[test]
fn out_of_range_values_are_clamped_next_to_ignored_ones() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = write_config(
        dir.path(),
        "font_size = 400\nfile_display = \"name\"\nclock_format = \"sundial\"\n",
    )?;
    let loaded = AppConfig::load_checked(&path)?;
    assert_eq!(ignored_keys(&loaded), ["clock_format"]);
    assert!((loaded.config.font_size - MAX_FONT_SIZE).abs() < f32::EPSILON);
    assert_eq!(loaded.config.file_display, FileDisplay::Name);
    assert_valid_settings_kept(&loaded.config);
    Ok(())
}

#[test]
fn a_file_that_is_not_toml_starts_with_defaults_and_names_one_backup() -> Result<(), Box<dyn Error>>
{
    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    fs::write(&path, "theme_id = \"one-dark\"\nfont_size = \n")?;
    let loaded = AppConfig::load_or_default(&path);
    assert_eq!(loaded.config, AppConfig::of_a_file());
    let [backup] = backups(dir.path())?
        .try_into()
        .map_err(|_| "expected one backup")?;
    let Some(ConfigNotice::Reset {
        reason,
        backup: Some(named),
    }) = &loaded.notice
    else {
        return Err("expected a reset notice with a backup".into());
    };
    assert_eq!(named, &backup);
    assert!(reason.starts_with("it is not valid TOML"), "{reason}");
    let message = loaded.notice.as_ref().ok_or("no notice")?.message();
    let backup_name = backup.file_name().ok_or("no file name")?.to_string_lossy();
    assert!(message.contains(backup_name.as_ref()), "{message}");
    assert!(message.contains("default settings"), "{message}");
    Ok(())
}

#[test]
fn an_unsupported_schema_starts_with_defaults_even_with_invalid_values()
-> Result<(), Box<dyn Error>> {
    for raw in [
        "schema_version = 2\ntheme_id = \"one-dark\"\n",
        "schema_version = 2\nsidebar_position = \"middle\"\n",
    ] {
        let dir = tempdir()?;
        let path = dir.path().join("config.toml");
        fs::write(&path, raw)?;
        let loaded = AppConfig::load_or_default(&path);
        assert_eq!(loaded.config, AppConfig::of_a_file());
        assert_eq!(backups(dir.path())?.len(), 1);
        let Some(ConfigNotice::Reset { reason, .. }) = &loaded.notice else {
            return Err("expected a reset notice".into());
        };
        assert_eq!(reason, "this version does not support schema_version 2");
        assert_eq!(fs::read_to_string(&path)?, raw);
    }
    Ok(())
}

#[test]
fn reloading_an_edited_file_reports_ignored_keys_or_rejects_it() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = write_config(dir.path(), "sidebar_position = \"middle\"\n")?;
    let loaded = AppConfig::reload(&path).map_err(|notice| notice.message())?;
    assert_eq!(ignored_keys(&loaded), ["sidebar_position"]);
    assert_valid_settings_kept(&loaded.config);

    fs::write(&path, "theme_id = [\n")?;
    let Err(notice) = AppConfig::reload(&path) else {
        return Err("a file that is not TOML must not apply".into());
    };
    assert!(matches!(notice, ConfigNotice::NotApplied { .. }));
    assert!(notice.message().contains("The previous settings stay."));
    assert_eq!(backups(dir.path())?, Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn messages_name_the_ignored_keys() {
    assert_eq!(
        ConfigNotice::IgnoredKeys(vec![String::from("remote.port")]).message(),
        "Ignored an invalid value in config.toml: remote.port. It uses its default."
    );
    assert_eq!(
        ConfigNotice::IgnoredKeys(vec![String::from("theme_id"), String::from("tab_size")])
            .message(),
        "Ignored invalid values in config.toml: theme_id, tab_size. They use their defaults."
    );
    assert_eq!(
        ConfigNotice::Reset {
            reason: String::from("it could not be read (denied)"),
            backup: None,
        }
        .message(),
        "config.toml was not used because it could not be read (denied). CresoEdit started with default settings."
    );
}

#[test]
fn only_a_missing_file_is_a_first_start() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let missing = AppConfig::load_or_default(&dir.path().join("config.toml"));
    assert!(missing.first_start);
    let path = write_config(dir.path(), "sidebar_position = \"middle\"\n")?;
    assert!(!AppConfig::load_or_default(&path).first_start);
    std::fs::write(&path, "not toml [")?;
    assert!(!AppConfig::load_or_default(&path).first_start);
    Ok(())
}

/// The notice must not name a copy that does not exist.
#[cfg(unix)]
#[test]
fn a_reset_without_a_backup_says_so_and_leaves_the_file() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempdir()?;
    let path = dir.path().join("config.toml");
    fs::write(&path, "not toml [")?;
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500))?;
    let blocked = fs::write(dir.path().join("probe"), "").is_err();
    let loaded = AppConfig::load_or_default(&path);
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
    if !blocked {
        return Ok(()); // Root writes everywhere.
    }
    assert_eq!(loaded.config, AppConfig::of_a_file());
    assert!(matches!(
        loaded.notice,
        Some(ConfigNotice::Reset { backup: None, .. })
    ));
    assert_eq!(backups(dir.path())?, Vec::<PathBuf>::new());
    assert_eq!(fs::read_to_string(&path)?, "not toml [");
    Ok(())
}
