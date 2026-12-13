use std::error::Error;
use std::path::Path;

use super::*;
use crate::config::AppConfig;
use crate::workspace_profiles::ProfileSettings;

fn settings(font_size: f32) -> ProfileSettings {
    ProfileSettings {
        font_size: Some(font_size),
        ..ProfileSettings::default()
    }
}

#[test]
fn create_rename_update_and_remove() -> Result<(), ProfileError> {
    let mut store = WorkspaceProfiles::default();
    let id = store.create("  Writing ", settings(16.0))?;
    assert_eq!(store.get(&id).map(|p| p.name.as_str()), Some("Writing"));

    store.rename(&id, "Docs")?;
    assert_eq!(store.get(&id).map(|p| p.name.as_str()), Some("Docs"));

    store.update(&id, settings(18.0))?;
    assert_eq!(
        store.get(&id).and_then(|p| p.settings.font_size),
        Some(18.0)
    );

    let removed = store.remove(&id)?;
    assert_eq!(removed.name, "Docs");
    assert_eq!(store.profiles(), []);
    assert_eq!(store.remove(&id), Err(ProfileError::NotFound));
    assert_eq!(store.rename(&id, "Again"), Err(ProfileError::NotFound));
    assert_eq!(
        store.update(&id, settings(1.0)),
        Err(ProfileError::NotFound)
    );
    Ok(())
}

#[test]
fn names_are_checked() -> Result<(), ProfileError> {
    let mut store = WorkspaceProfiles::default();
    let first = store.create("Review", settings(14.0))?;
    assert_eq!(
        store.create("   ", settings(14.0)),
        Err(ProfileError::EmptyName)
    );
    assert_eq!(
        store.create("review", settings(14.0)),
        Err(ProfileError::DuplicateName("review".into()))
    );
    let long = "x".repeat(MAX_PROFILE_NAME_CHARS + 1);
    assert_eq!(
        store.create(&long, settings(14.0)),
        Err(ProfileError::NameTooLong)
    );
    // A profile may keep its own name in a different case.
    store.rename(&first, "REVIEW")?;
    let second = store.create("Focus", settings(14.0))?;
    assert_eq!(
        store.rename(&second, "Review"),
        Err(ProfileError::DuplicateName("Review".into()))
    );
    assert_ne!(first, second);
    Ok(())
}

#[test]
fn assignments_follow_projects_and_removal() -> Result<(), ProfileError> {
    let mut store = WorkspaceProfiles::default();
    let a = store.create("A", settings(12.0))?;
    let b = store.create("B", settings(20.0))?;
    let web = Path::new("/work/web");
    let api = Path::new("/work/api");

    assert!(store.assign(web, Some(&a))?);
    assert!(!store.assign(web, Some(&a))?);
    assert!(store.assign(api, Some(&b))?);
    assert_eq!(store.assigned(web).map(|p| p.id.as_str()), Some(a.as_str()));
    assert_eq!(
        store.assign(web, Some("missing")),
        Err(ProfileError::NotFound)
    );

    // Removing the active profile of a project leaves that project without one.
    store.remove(&a)?;
    assert!(store.assigned(web).is_none());
    assert_eq!(store.assigned(api).map(|p| p.id.as_str()), Some(b.as_str()));

    assert!(store.assign(api, None)?);
    assert!(!store.assign(api, None)?);
    assert!(store.assigned(api).is_none());
    Ok(())
}

#[test]
fn removed_ids_are_not_reused() -> Result<(), ProfileError> {
    let mut store = WorkspaceProfiles::default();
    let first = store.create("One", settings(12.0))?;
    store.remove(&first)?;
    let second = store.create("Two", settings(12.0))?;
    let third = store.create("Three", settings(12.0))?;
    assert_ne!(first, second);
    assert_ne!(second, third);
    Ok(())
}

#[test]
fn save_and_load_round_trip() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("nested").join(PROFILES_FILE_NAME);
    let mut store = WorkspaceProfiles::default();
    let mut config = AppConfig::default();
    config
        .keybindings
        .insert("quick_open".into(), vec!["cmd-t".into(), "cmd-p".into()]);
    config.keybindings.insert("zoom_in".into(), Vec::new());
    let id = store.create("Full", ProfileSettings::capture(&config, true))?;
    store.create("Partial", settings(15.0))?;
    store.assign(Path::new("/work/web"), Some(&id))?;

    store.save_to(&path)?;
    let loaded = WorkspaceProfiles::load(&path)?;

    assert_eq!(loaded, store);
    Ok(())
}

#[test]
fn a_missing_file_means_no_profiles() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let loaded = WorkspaceProfiles::load(&dir.path().join(PROFILES_FILE_NAME))?;
    assert_eq!(loaded, WorkspaceProfiles::default());
    Ok(())
}

#[test]
fn unreadable_parts_are_left_out() -> Result<(), Box<dyn Error>> {
    let text = r#"
schema_version = 1

[assignments]
"/work/web" = "a"
"/work/gone" = "deleted"

[[profiles]]
id = "a"
name = "Old"
future_setting = true
[profiles.settings]
font_size = 16.0
sidebar_position = "top"
keymap_preset = "vim"

[[profiles]]
name = "No id"

[[profiles]]
id = "a"
name = "Repeated id"

[[profiles]]
id = "b"
name = "  "

[[profiles]]
id = "c"
name = "old"
"#;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(PROFILES_FILE_NAME);
    std::fs::write(&path, text)?;

    let loaded = WorkspaceProfiles::load(&path)?;

    let names: Vec<&str> = loaded.profiles().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Old", "Profile", "old 2"]);
    let old = loaded.get("a").map(|p| &p.settings);
    assert_eq!(old.and_then(|s| s.font_size), Some(16.0));
    assert_eq!(old.and_then(|s| s.sidebar_position), None);
    assert_eq!(old.and_then(|s| s.keymap_preset), None);
    assert!(loaded.assigned(Path::new("/work/web")).is_some());
    assert!(loaded.assigned(Path::new("/work/gone")).is_none());
    Ok(())
}

#[test]
fn a_damaged_file_or_newer_version_is_an_error() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(PROFILES_FILE_NAME);
    std::fs::write(&path, "not = [toml")?;
    assert!(WorkspaceProfiles::load(&path).is_err());
    std::fs::write(&path, "schema_version = 99\n")?;
    assert!(matches!(
        WorkspaceProfiles::load(&path),
        Err(CoreError::UnsupportedSchema { found: 99, .. })
    ));
    Ok(())
}
