use std::error::Error;
use std::fs;
use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::ProviderId;

type TestResult = Result<(), Box<dyn Error>>;

fn file(value: &Value) -> Result<(tempfile::TempDir, PathBuf), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    fs::write(&path, serde_json::to_string(value)?)?;
    Ok((dir, path))
}

fn raw(path: &Path) -> Result<Value, Box<dyn Error>> {
    Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
}

fn edit(path: &Path, change: impl FnOnce(&mut AgentProfilesConfig)) -> Result<(), AgentError> {
    AgentProfilesConfig::edit_file(path, |config| {
        change(config);
        Ok(())
    })
}

fn account(id: &str) -> Value {
    json!({ "id": id, "provider": "codex", "label": id, "account_hint": null,
            "config_dir": format!("/accounts/{id}"), "is_default": false })
}

#[test]
fn unknown_entries_of_every_kind_stay() -> TestResult {
    let mut work = account("codex-work");
    if let Some(work) = work.as_object_mut() {
        work.insert("color".into(), json!("red"));
    }
    let (_dir, path) = file(&json!({
        "schema_version": 1,
        "future": { "deep": [1, 2] },
        "profiles": [work, { "id": "nova-default", "provider": "nova", "label": "Nova" }],
        "disabled_providers": ["nova"],
        "default_provider": "nova",
        "preferred_models": { "nova": "n1" },
    }))?;
    edit(&path, |config| {
        config.set_provider_enabled(ProviderId::Cursor, false);
        config.set_preferred_model(ProviderId::Codex, "gpt");
        config.update_account_hint(ProviderId::Codex, Some("codex-work"), Some("me".into()));
    })?;
    let saved = raw(&path)?;
    assert_eq!(saved["future"], json!({ "deep": [1, 2] }));
    assert_eq!(saved["disabled_providers"], json!(["cursor", "nova"]));
    assert_eq!(saved["default_provider"], "nova");
    assert_eq!(
        saved["preferred_models"],
        json!({ "nova": "n1", "codex": "gpt" })
    );
    let profiles = saved["profiles"].as_array().ok_or("no profiles")?;
    let find = |id: &str| profiles.iter().find(|profile| profile["id"] == id);
    assert_eq!(find("codex-work").ok_or("lost")?["color"], "red");
    assert_eq!(find("codex-work").ok_or("lost")?["account_hint"], "me");
    assert!(find("nova-default").is_some());

    // A default picked here replaces one this build does not know, even the fallback.
    edit(&path, |config| {
        config.set_default_provider(ProviderId::Antigravity);
    })?;
    assert_eq!(raw(&path)?["default_provider"], "antigravity");
    edit(&path, |config| {
        config.clear_preferred_model(ProviderId::Codex);
        config.set_provider_enabled(ProviderId::Cursor, true);
    })?;
    let saved = raw(&path)?;
    assert_eq!(saved["preferred_models"], json!({ "nova": "n1" }));
    assert_eq!(saved["disabled_providers"], json!(["nova"]));
    Ok(())
}

#[test]
fn a_changed_built_in_account_is_saved_even_when_the_file_lacks_it() -> TestResult {
    let (_dir, path) = file(&json!({ "schema_version": 1 }))?;
    edit(&path, |config| {
        config.update_account_hint(ProviderId::Claude, None, Some("me".into()));
    })?;
    let config = AgentProfilesConfig::load_checked(&path)?;
    let hint = config
        .active_profile(ProviderId::Claude)
        .and_then(|profile| profile.account_hint.as_deref());
    assert_eq!(hint, Some("me"));
    Ok(())
}

#[test]
fn an_unusable_file_is_never_written() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    for bytes in [&b"{ not json"[..], b"{\"schema_version\": 99}", b"\xff\xfe"] {
        fs::write(&path, bytes)?;
        assert!(AgentProfilesConfig::load_checked(&path).is_err());
        assert!(edit(&path, |config| config.codex_network_access = false).is_err());
        assert_eq!(fs::read(&path)?, bytes);
        // Nor is a backup made: nothing was replaced.
        let names: Vec<_> = fs::read_dir(dir.path())?
            .filter_map(|entry| Some(entry.ok()?.file_name()))
            .filter(|name| name != ".settings.lock")
            .collect();
        assert_eq!(names, ["agents.json"]);
    }
    Ok(())
}

#[test]
fn a_refused_or_empty_change_writes_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    let refused = AgentProfilesConfig::edit_file(&path, |config| {
        config.set_active_profile(ProviderId::Codex, "missing")
    });
    assert!(refused.is_err());
    edit(&path, |_| {})?;
    assert!(!path.exists());
    Ok(())
}

#[test]
fn the_app_and_the_terminal_keep_each_others_changes() -> TestResult {
    let (dir, path) = file(&json!({ "profiles": [account("codex-a"), account("codex-b")] }))?;
    let (mut app, mut ours) = ProfilesFileSync::load(path.clone());

    // The terminal adds, removes, and switches; the app has not looked at the file yet.
    AgentProfilesConfig::edit_file(&path, |config| {
        config.remove_profile("codex-a")?;
        config.add_isolated_profile(ProviderId::Claude, "Work", dir.path())
    })?;
    ours.update_account_hint(ProviderId::Codex, Some("codex-a"), Some("gone".into()));
    ours.update_account_hint(ProviderId::Codex, Some("codex-b"), Some("b".into()));
    ours.set_provider_enabled(ProviderId::Cursor, false);
    let ProfilesWrite::Merged(change) = app.write(&ours)? else {
        return Err("the other change was not reported".into());
    };
    let saved = AgentProfilesConfig::load_checked(&path)?;
    assert_eq!(change.config, saved);
    assert!(
        saved.profile_by_id("codex-a").is_none(),
        "removed stays removed"
    );
    let hint = |id: &str| saved.profile_by_id(id).and_then(|p| p.account_hint.clone());
    assert_eq!(hint("codex-b").as_deref(), Some("b"));
    assert_eq!(
        saved
            .active_profile(ProviderId::Claude)
            .map(|p| p.id.as_str()),
        Some("claude-work")
    );
    assert!(!saved.is_provider_enabled(ProviderId::Cursor));

    // A setting the app changes meanwhile survives applying the reported change.
    ours.codex_network_access = false;
    let merged = AgentProfilesConfig::merge_three_way(&change.previous, &ours, &change.config);
    assert!(!merged.codex_network_access);
    assert!(merged.profile_by_id("claude-work").is_some());
    assert_eq!(app.check_disk(), ProfilesDiskCheck::Unchanged);
    app.write(&merged)?;
    assert!(!AgentProfilesConfig::load_checked(&path)?.codex_network_access);
    Ok(())
}

#[test]
fn a_change_on_disk_is_reported_once_and_own_writes_never() -> TestResult {
    let (_dir, path) = file(&json!({}))?;
    let (mut app, mut ours) = ProfilesFileSync::load(path.clone());
    assert_eq!(app.check_disk(), ProfilesDiskCheck::Unchanged);
    ours.set_preferred_model(ProviderId::Codex, "gpt");
    assert_eq!(app.write(&ours)?, ProfilesWrite::Saved);
    assert_eq!(app.check_disk(), ProfilesDiskCheck::Unchanged);

    edit(&path, |config| {
        config.set_default_provider(ProviderId::Claude);
    })?;
    let ProfilesDiskCheck::Changed(change) = app.check_disk() else {
        return Err("the change was not reported".into());
    };
    assert_eq!(change.previous, ours);
    assert_eq!(change.config.default_provider, ProviderId::Claude);
    assert_eq!(app.check_disk(), ProfilesDiskCheck::Unchanged);
    Ok(())
}

#[test]
fn an_unusable_change_holds_the_app_back_until_it_is_fixed() -> TestResult {
    let (_dir, path) = file(&json!({}))?;
    let (mut app, mut ours) = ProfilesFileSync::load(path.clone());
    fs::write(&path, "{ half")?;
    ours.set_default_provider(ProviderId::Codex);
    assert!(matches!(
        app.write(&ours)?,
        ProfilesWrite::HeldBack(Some(_))
    ));
    assert_eq!(app.write(&ours)?, ProfilesWrite::HeldBack(None));
    assert_eq!(fs::read_to_string(&path)?, "{ half");

    fs::write(&path, r#"{ "codex_network_access": false }"#)?;
    let ProfilesDiskCheck::Changed(change) = app.check_disk() else {
        return Err("the fixed file was not reported".into());
    };
    let merged = AgentProfilesConfig::merge_three_way(&change.previous, &ours, &change.config);
    app.write(&merged)?;
    let saved = AgentProfilesConfig::load_checked(&path)?;
    assert!(!saved.codex_network_access);
    assert_eq!(saved.default_provider, ProviderId::Codex);
    Ok(())
}

#[test]
fn held_back_changes_are_saved_when_the_old_file_returns() -> TestResult {
    let (_dir, path) = file(&json!({}))?;
    let old = fs::read(&path)?;
    let (mut app, mut ours) = ProfilesFileSync::load(path.clone());
    fs::write(&path, "{ half")?;
    ours.set_provider_enabled(ProviderId::Cursor, false);
    assert!(matches!(app.write(&ours)?, ProfilesWrite::HeldBack(_)));
    fs::write(&path, old)?;
    let ProfilesDiskCheck::Changed(change) = app.check_disk() else {
        return Err("the restored file was not reported".into());
    };
    let merged = AgentProfilesConfig::merge_three_way(&change.previous, &ours, &change.config);
    assert_eq!(merged, ours);
    assert_ne!(merged, change.config, "the app saves what is missing");
    app.write(&merged)?;
    assert_eq!(AgentProfilesConfig::load_checked(&path)?, ours);
    Ok(())
}

#[test]
fn a_file_unusable_since_launch_is_reported_with_the_first_save() -> TestResult {
    let (_dir, path) = file(&json!({ "schema_version": 1 }))?;
    let (mut app, ours) = ProfilesFileSync::load(path.clone());
    fs::write(&path, "{ half")?;
    // As if the launch had already seen this file but could not back it up.
    app.checked_stamp = DiskStamp::read(&path);
    assert!(matches!(
        app.write(&ours)?,
        ProfilesWrite::HeldBack(Some(_))
    ));
    assert_eq!(app.write(&ours)?, ProfilesWrite::HeldBack(None));
    Ok(())
}

#[test]
fn a_file_backed_up_at_launch_is_replaced() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    fs::write(&path, "{ broken")?;
    let (mut app, ours) = ProfilesFileSync::load(path.clone());
    assert_eq!(app.write(&ours)?, ProfilesWrite::Saved);
    assert_eq!(AgentProfilesConfig::load_checked(&path)?, ours);
    let backups = fs::read_dir(dir.path())?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("agents-recovery")
        })
        .count();
    assert_eq!(backups, 1);
    Ok(())
}
