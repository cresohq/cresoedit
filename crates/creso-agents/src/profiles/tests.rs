use super::*;

#[test]
fn provider_visibility_defaults_on_and_persists_independently() -> Result<(), AgentError> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    std::fs::write(&path, r#"{"default_provider":"claude"}"#)?;
    let mut config = AgentProfilesConfig::load_from(&path);
    assert_eq!(
        config.enabled_providers().collect::<Vec<_>>(),
        ALL_PROVIDERS
    );
    assert!(config.set_provider_enabled(ProviderId::Claude, false));
    assert!(!config.set_provider_enabled(ProviderId::Claude, false));
    config.save_to(&path)?;

    let mut config = AgentProfilesConfig::load_from(&path);
    assert_eq!(config.default_provider, ProviderId::Claude);
    assert!(!config.is_provider_enabled(ProviderId::Claude));
    assert!(config.is_provider_enabled(ProviderId::Codex));
    assert!(config.set_provider_enabled(ProviderId::Claude, true));
    assert_eq!(
        config.enabled_providers().collect::<Vec<_>>(),
        ALL_PROVIDERS
    );
    Ok(())
}

#[test]
fn defaults_populate_all_providers() {
    let config = AgentProfilesConfig::default();
    for provider in ALL_PROVIDERS {
        let active = config.active_profile(provider);
        assert!(active.is_some());
        assert_eq!(active.map(|p| p.is_default), Some(true));
    }
}

#[test]
fn isolated_profiles_create_env_overrides_for_codex_and_cursor() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let mut config = AgentProfilesConfig::default();

    let codex_work = config.add_isolated_profile(ProviderId::Codex, "Work Account", temp.path())?;
    let config_dir = codex_work
        .config_dir
        .as_ref()
        .ok_or_else(|| AgentError::InvalidProfile(String::from("missing codex config dir")))?;
    assert!(config_dir.exists());
    let seeded_toml = std::fs::read_to_string(config_dir.join("config.toml"))?;
    assert!(seeded_toml.contains("network_access = true"));
    let env = AgentProfilesConfig::env_overrides_for_profile(Some(&codex_work));
    assert_eq!(env.len(), 1);
    assert_eq!(env.first().map(|(k, _)| k.as_str()), Some("CODEX_HOME"));

    let cursor_priv = config.add_isolated_profile(ProviderId::Cursor, "Personal", temp.path())?;
    let env_cur = AgentProfilesConfig::env_overrides_for_profile(Some(&cursor_priv));
    assert_eq!(
        env_cur.first().map(|(k, _)| k.as_str()),
        Some("CURSOR_CONFIG_DIR")
    );

    let agy_err = config.add_isolated_profile(ProviderId::Antigravity, "Second", temp.path());
    assert!(matches!(agy_err, Err(AgentError::Unsupported(_))));

    // Persist and reload cleanly.
    let save_path = temp.path().join("agents.json");
    config.save_to(&save_path)?;
    let reloaded = AgentProfilesConfig::load_from(&save_path);
    assert_eq!(reloaded.profiles_for(ProviderId::Codex).len(), 2);
    assert_eq!(
        reloaded
            .active_profile(ProviderId::Codex)
            .map(|p| p.id.as_str()),
        Some(codex_work.id.as_str())
    );

    Ok(())
}

#[test]
fn codex_network_access_defaults_on_and_persists() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    let mut config = AgentProfilesConfig::default();
    assert!(config.codex_network_access);
    config.codex_network_access = false;
    config.save_to(&path)?;
    let reloaded = AgentProfilesConfig::load_from(&path);
    assert_eq!(reloaded.schema_version, SCHEMA_VERSION);
    assert!(!reloaded.codex_network_access);
    Ok(())
}

/// `agents-recovery*.json` backups next to `agents.json` in `dir`.
fn recovery_backups(dir: &Path) -> Result<Vec<PathBuf>, AgentError> {
    let mut backups = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(storage::RECOVERY_PREFIX)
        {
            backups.push(entry.path());
        }
    }
    Ok(backups)
}

#[test]
fn unsupported_schema_is_backed_up_and_replaced_with_defaults() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    std::fs::write(&path, r#"{"schema_version":9,"default_provider":"codex"}"#)?;
    let recovered = AgentProfilesConfig::load_from(&path);
    assert_eq!(recovered.schema_version, SCHEMA_VERSION);
    assert_eq!(recovery_backups(temp.path())?.len(), 1);
    Ok(())
}

#[test]
fn missing_file_yields_defaults_without_backup() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    let config = AgentProfilesConfig::load_from(&path);
    assert_eq!(config, AgentProfilesConfig::default());
    assert_eq!(std::fs::read_dir(temp.path())?.count(), 0);
    Ok(())
}

#[test]
fn invalid_utf8_is_backed_up_and_replaced_with_defaults() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    let raw = b"{\"schema_version\":1,\"default_provider\":\"codex\",\"x\":\"\xff\xfe\"}";
    std::fs::write(&path, raw)?;

    let config = AgentProfilesConfig::load_from(&path);
    assert_eq!(config.default_provider, FALLBACK_DEFAULT_PROVIDER);
    let backups = recovery_backups(temp.path())?;
    assert_eq!(backups.len(), 1);
    for backup in &backups {
        assert_eq!(std::fs::read(backup)?, raw);
    }
    Ok(())
}

/// Regression test for #254: a file that cannot be read was silently replaced by the next save.
#[cfg(unix)]
#[test]
fn unreadable_file_is_moved_aside_before_defaults_are_saved() -> Result<(), AgentError> {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    let raw = r#"{"schema_version":1,"default_provider":"codex"}"#;
    std::fs::write(&path, raw)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))?;
    if std::fs::read(&path).is_ok() {
        // Running as root: permissions do not block reads, so there is nothing to test.
        return Ok(());
    }

    let config = AgentProfilesConfig::load_from(&path);
    assert_eq!(config.default_provider, FALLBACK_DEFAULT_PROVIDER);
    assert!(std::fs::symlink_metadata(&path).is_err());
    config.save_to(&path)?;

    let backups = recovery_backups(temp.path())?;
    assert_eq!(backups.len(), 1);
    for backup in &backups {
        std::fs::set_permissions(backup, std::fs::Permissions::from_mode(0o600))?;
        assert_eq!(std::fs::read_to_string(backup)?, raw);
    }
    Ok(())
}

#[test]
fn save_writes_through_unique_temp_file() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    // The old fixed temp name is taken, which made every save fail.
    std::fs::create_dir(temp.path().join("agents.json.tmp"))?;

    let config = AgentProfilesConfig {
        default_provider: ProviderId::Codex,
        ..AgentProfilesConfig::default()
    };
    config.save_to(&path)?;

    assert_eq!(
        AgentProfilesConfig::load_from(&path).default_provider,
        ProviderId::Codex
    );
    // Nothing but the saved file and the pre-existing directory is left behind.
    assert_eq!(std::fs::read_dir(temp.path())?.count(), 2);
    Ok(())
}

#[test]
fn concurrent_saves_never_leave_a_mixed_file() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    let writers: Vec<_> = [ProviderId::Codex, ProviderId::Claude]
        .into_iter()
        .map(|provider| {
            let path = path.clone();
            std::thread::spawn(move || -> Result<(), AgentError> {
                let mut config = AgentProfilesConfig {
                    default_provider: provider,
                    ..AgentProfilesConfig::default()
                };
                config
                    .custom_binaries
                    .insert(provider, PathBuf::from("x".repeat(4096)));
                for _ in 0..25 {
                    config.save_to(&path)?;
                }
                Ok(())
            })
        })
        .collect();
    for writer in writers {
        writer
            .join()
            .map_err(|_| AgentError::Io(std::io::Error::other("writer panicked")))??;
    }

    let saved = AgentProfilesConfig::parse(&std::fs::read_to_string(&path)?)?;
    assert!(saved.custom_binaries.contains_key(&saved.default_provider));
    assert_eq!(saved.custom_binaries.len(), 1);
    assert_eq!(std::fs::read_dir(temp.path())?.count(), 1);
    Ok(())
}

/// Regression (Windows): replacing `agents.json` while another writer or a reader has it open
/// failed with "Access is denied", and a reader that hit it moved the file aside and fell back to
/// defaults, so the next save dropped the user's profiles.
#[test]
fn concurrent_saves_and_loads_keep_the_users_settings() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    let config_for = |provider| {
        let mut config = AgentProfilesConfig {
            default_provider: provider,
            ..AgentProfilesConfig::default()
        };
        config
            .custom_binaries
            .insert(provider, PathBuf::from("x".repeat(4096)));
        config
    };
    config_for(ProviderId::Codex).save_to(&path)?;

    let writers = [ProviderId::Codex, ProviderId::Claude].map(|provider| {
        let (path, config) = (path.clone(), config_for(provider));
        std::thread::spawn(move || -> Result<(), AgentError> {
            for _ in 0..40 {
                config.save_to(&path)?;
            }
            Ok(())
        })
    });
    let readers = [0, 1].map(|_| {
        let path = path.clone();
        std::thread::spawn(move || {
            (0..80)
                .map(|_| AgentProfilesConfig::load_from(&path))
                .filter(|loaded| {
                    !loaded
                        .custom_binaries
                        .contains_key(&loaded.default_provider)
                })
                .count()
        })
    });
    for writer in writers {
        writer
            .join()
            .map_err(|_| AgentError::Io(std::io::Error::other("writer panicked")))??;
    }
    for reader in readers {
        let fell_back = reader
            .join()
            .map_err(|_| AgentError::Io(std::io::Error::other("reader panicked")))?;
        assert_eq!(fell_back, 0, "a load fell back to defaults");
    }

    let saved = AgentProfilesConfig::load_from(&path);
    assert!(saved.custom_binaries.contains_key(&saved.default_provider));
    let names: Vec<_> = std::fs::read_dir(temp.path())?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<_, _>>()?;
    assert_eq!(
        names,
        ["agents.json"],
        "no recovery copies or temp files left"
    );
    Ok(())
}

#[test]
fn preferred_models_persist_independently_per_provider() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let save_path = temp.path().join("agents.json");

    let mut config = AgentProfilesConfig::default();
    assert_eq!(config.preferred_model(ProviderId::Antigravity), None);
    config.set_preferred_model(ProviderId::Antigravity, "gemini-3-pro");
    config.set_preferred_model(ProviderId::Codex, "gpt-5.4");
    config.set_preferred_model(ProviderId::Cursor, "claude-4.5-sonnet");
    // Latest change for a provider overwrites only that provider's saved model.
    config.set_preferred_model(ProviderId::Codex, "gpt-5-codex");
    config.set_preferred_model(ProviderId::Cursor, "   ");

    config.save_to(&save_path)?;
    let reloaded = AgentProfilesConfig::load_from(&save_path);
    assert_eq!(
        reloaded.preferred_model(ProviderId::Antigravity),
        Some("gemini-3-pro")
    );
    assert_eq!(
        reloaded.preferred_model(ProviderId::Codex),
        Some("gpt-5-codex")
    );
    assert_eq!(
        reloaded.preferred_model(ProviderId::Cursor),
        Some("claude-4.5-sonnet")
    );
    Ok(())
}

#[test]
fn preferred_config_persists_independently_per_provider() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let save_path = temp.path().join("agents.json");

    let mut config = AgentProfilesConfig::default();
    assert!(config.preferred_config_for(ProviderId::Codex).is_empty());
    config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "high");
    config.set_preferred_config(ProviderId::Cursor, "thought_level", "extra_high");
    config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "medium");
    config.set_preferred_config(ProviderId::Codex, "   ", "ignored");
    config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "  ");

    config.save_to(&save_path)?;
    let reloaded = AgentProfilesConfig::load_from(&save_path);
    assert_eq!(
        reloaded
            .preferred_config_for(ProviderId::Codex)
            .get("reasoning_effort")
            .map(String::as_str),
        Some("medium")
    );
    assert_eq!(
        reloaded
            .preferred_config_for(ProviderId::Cursor)
            .get("thought_level")
            .map(String::as_str),
        Some("extra_high")
    );
    assert!(
        reloaded
            .preferred_config_for(ProviderId::Antigravity)
            .is_empty()
    );
    Ok(())
}

#[test]
fn workspace_prefs_isolate_models_and_approval_per_cwd() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let private = temp.path().join("private");
    let work = temp.path().join("work");
    std::fs::create_dir_all(&private)?;
    std::fs::create_dir_all(&work)?;
    let save_path = temp.path().join("agents.json");

    let mut config = AgentProfilesConfig::default();
    config.set_preferred_model(ProviderId::Codex, "gpt-global");
    config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "low");

    // Unconfigured workspace inherits globals.
    assert_eq!(
        config.approval_mode_for_workspace(&private),
        ApprovalMode::Ask
    );
    assert_eq!(
        config.preferred_model_for_workspace(&private, ProviderId::Codex),
        Some("gpt-global")
    );
    assert_eq!(
        config
            .preferred_config_for_workspace(&private, ProviderId::Codex)
            .get("reasoning_effort")
            .map(String::as_str),
        Some("low")
    );

    config.set_approval_mode_for_workspace(&private, ApprovalMode::AutoApprove);
    config.set_preferred_model_for_workspace(&private, ProviderId::Codex, "gpt-private");
    config.set_preferred_config_for_workspace(
        &private,
        ProviderId::Codex,
        "reasoning_effort",
        "high",
    );
    config.set_preferred_model_for_workspace(&work, ProviderId::Codex, "gpt-work");
    config.set_preferred_model_for_workspace(&work, ProviderId::Codex, "   ");
    config.set_approval_mode_for_workspace(&work, ApprovalMode::Ask);

    assert_eq!(
        config.approval_mode_for_workspace(&private),
        ApprovalMode::AutoApprove
    );
    assert_eq!(
        config.preferred_model_for_workspace(&private, ProviderId::Codex),
        Some("gpt-private")
    );
    assert_eq!(
        config
            .preferred_config_for_workspace(&private, ProviderId::Codex)
            .get("reasoning_effort")
            .map(String::as_str),
        Some("high")
    );
    // Work keeps its own model; blank writes are ignored; approval is Ask.
    assert_eq!(
        config.preferred_model_for_workspace(&work, ProviderId::Codex),
        Some("gpt-work")
    );
    assert_eq!(config.approval_mode_for_workspace(&work), ApprovalMode::Ask);
    // Globals unchanged by workspace writes.
    assert_eq!(config.approval_mode, ApprovalMode::Ask);
    assert_eq!(
        config.preferred_model(ProviderId::Codex),
        Some("gpt-global")
    );

    config.save_to(&save_path)?;
    let reloaded = AgentProfilesConfig::load_from(&save_path);
    assert_eq!(
        reloaded.approval_mode_for_workspace(&private),
        ApprovalMode::AutoApprove
    );
    assert_eq!(
        reloaded.preferred_model_for_workspace(&private, ProviderId::Codex),
        Some("gpt-private")
    );
    assert_eq!(
        reloaded.preferred_model_for_workspace(&work, ProviderId::Codex),
        Some("gpt-work")
    );
    assert_eq!(
        reloaded
            .preferred_config_for_workspace(&private, ProviderId::Codex)
            .get("reasoning_effort")
            .map(String::as_str),
        Some("high")
    );
    // Workspace without an entry still falls back to globals after reload.
    let other = temp.path().join("other");
    std::fs::create_dir_all(&other)?;
    assert_eq!(
        reloaded.preferred_model_for_workspace(&other, ProviderId::Codex),
        Some("gpt-global")
    );
    Ok(())
}

/// `agents.json` as written by a build that knows a provider (`future`) this build does not.
const FILE_WITH_UNKNOWN_PROVIDER: &str = r#"{
    "schema_version": 1,
    "custom_binaries": { "future": "/opt/future/bin/future" },
    "profiles": [
        { "id": "codex-default", "provider": "codex", "label": "Default",
          "account_hint": null, "config_dir": null, "is_default": true },
        { "id": "codex-private", "provider": "codex", "label": "Private",
          "account_hint": "me@example.com", "config_dir": "/tmp/codex-private", "is_default": false },
        { "id": "future-default", "provider": "future", "label": "Default",
          "account_hint": null, "config_dir": null, "is_default": true, "new_field": 7 }
    ],
    "active_profiles": { "codex": "codex-private", "future": "future-default" },
    "disabled_providers": ["future"],
    "default_provider": "future",
    "approval_mode": "ask",
    "preferred_models": { "codex": "gpt-5", "future": "future-1" },
    "preferred_config": { "future": { "effort": "max" } },
    "workspace_prefs": {
        "/work": { "preferred_models": { "codex": "gpt-work", "future": "future-work" } }
    }
}"#;

#[test]
fn unknown_providers_do_not_reset_agents_json() -> Result<(), AgentError> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    std::fs::write(&path, FILE_WITH_UNKNOWN_PROVIDER)?;
    let config = AgentProfilesConfig::load_from(&path);

    let recovery_files = std::fs::read_dir(dir.path())?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("agents-recovery")
        })
        .count();
    assert_eq!(recovery_files, 0);
    assert_eq!(
        config
            .active_profile(ProviderId::Codex)
            .map(|p| p.id.as_str()),
        Some("codex-private")
    );
    assert!(config.profile_by_id("future-default").is_none());
    assert_eq!(config.default_provider, ProviderId::Antigravity);
    assert_eq!(config.preferred_model(ProviderId::Codex), Some("gpt-5"));
    assert_eq!(
        config.preferred_model_for_workspace(Path::new("/work"), ProviderId::Codex),
        Some("gpt-work")
    );
    Ok(())
}

#[test]
fn unknown_provider_entries_round_trip_without_loss() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    std::fs::write(&path, FILE_WITH_UNKNOWN_PROVIDER)?;
    let mut config = AgentProfilesConfig::load_from(&path);
    config.set_preferred_model(ProviderId::Codex, "gpt-6");
    config.save_to(&path)?;

    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let original: serde_json::Value = serde_json::from_str(FILE_WITH_UNKNOWN_PROVIDER)?;
    for pointer in [
        "/custom_binaries/future",
        "/active_profiles/future",
        "/default_provider",
        "/preferred_models/future",
        "/preferred_config/future",
        "/workspace_prefs/~1work/preferred_models/future",
    ] {
        assert_eq!(
            saved.pointer(pointer),
            original.pointer(pointer),
            "{pointer}"
        );
    }
    let future_profile = original.pointer("/profiles/2");
    let saved_profiles = saved
        .get("profiles")
        .and_then(serde_json::Value::as_array)
        .ok_or("profiles missing")?;
    assert_eq!(
        saved_profiles
            .iter()
            .filter(|p| Some(*p) == future_profile)
            .count(),
        1
    );
    assert_eq!(
        saved.get("disabled_providers"),
        Some(&serde_json::json!(["future"]))
    );
    assert_eq!(
        saved.pointer("/preferred_models/codex"),
        Some(&serde_json::json!("gpt-6"))
    );
    assert_eq!(
        saved.pointer("/workspace_prefs/~1work/preferred_models/codex"),
        Some(&serde_json::json!("gpt-work"))
    );

    // Saving again keeps them a second time round, without duplicates.
    AgentProfilesConfig::load_from(&path).save_to(&path)?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&path)?)?,
        saved
    );
    Ok(())
}

#[test]
fn a_default_provider_chosen_here_replaces_the_unknown_one()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    std::fs::write(&path, FILE_WITH_UNKNOWN_PROVIDER)?;
    let mut config = AgentProfilesConfig::load_from(&path);
    config.default_provider = ProviderId::Claude;
    config.save_to(&path)?;
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    assert_eq!(
        saved.get("default_provider"),
        Some(&serde_json::json!("claude"))
    );
    Ok(())
}

#[test]
fn chat_profile_resolution_reports_missing_profiles() {
    let mut config = AgentProfilesConfig::default();
    let private = AccountProfile {
        id: String::from("codex-private"),
        provider: ProviderId::Codex,
        label: String::from("Private"),
        account_hint: None,
        config_dir: Some(PathBuf::from("/tmp/codex-private")),
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    config.profiles.push(private.clone());

    assert_eq!(
        config.resolve_chat_profile(ProviderId::Codex, Some("codex-private")),
        ChatProfile::Use(Some(&private))
    );
    assert_eq!(
        config.resolve_chat_profile(ProviderId::Codex, Some("codex-gone")),
        ChatProfile::Missing
    );
    // A profile of another provider never stands in for the chat's own.
    assert_eq!(
        config.resolve_chat_profile(ProviderId::Cursor, Some("codex-private")),
        ChatProfile::Missing
    );
    assert_eq!(
        config.resolve_chat_profile(ProviderId::Codex, None),
        ChatProfile::Use(config.active_profile(ProviderId::Codex))
    );
    // Providers with a single account keep using it.
    assert_eq!(
        config.resolve_chat_profile(ProviderId::OpenCode, Some("opencode-gone")),
        ChatProfile::Use(config.active_profile(ProviderId::OpenCode))
    );
}

#[test]
fn load_read_only_never_writes_backup_files() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    fs::write(&path, "{ invalid json")?;

    let loaded = AgentProfilesConfig::load_read_only_from(&path);
    assert_eq!(loaded, AgentProfilesConfig::default());

    let entries: Vec<_> = fs::read_dir(dir.path())?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("agents.json")]);

    fs::write(&path, [0xff, 0xfe])?;
    let loaded_invalid_utf8 = AgentProfilesConfig::load_read_only_from(&path);
    assert_eq!(loaded_invalid_utf8, AgentProfilesConfig::default());
    let entries: Vec<_> = fs::read_dir(dir.path())?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("agents.json")]);
    Ok(())
}
