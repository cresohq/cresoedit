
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

#[test]
fn unsupported_schema_is_backed_up_and_replaced_with_defaults() -> Result<(), AgentError> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("agents.json");
    std::fs::write(&path, r#"{"schema_version":9,"default_provider":"codex"}"#)?;
    let recovered = AgentProfilesConfig::load_from(&path);
    assert_eq!(recovered.schema_version, SCHEMA_VERSION);
    let backups = std::fs::read_dir(temp.path())?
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
