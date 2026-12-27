use std::error::Error;

use crate::ollama::{OLLAMA_PROVIDERS, ollama_profile_id};
use crate::{AgentProfilesConfig, ChatProfile, ProviderId};

fn ollama_ids(config: &AgentProfilesConfig) -> Vec<String> {
    config
        .profiles
        .iter()
        .filter(|profile| profile.is_model_server())
        .map(|profile| profile.id.clone())
        .collect()
}

#[test]
fn off_adds_no_profiles_and_no_choice() {
    let config = AgentProfilesConfig::default();
    assert_eq!(ollama_ids(&config), Vec::<String>::new());
    assert!(!config.has_profile_choice(ProviderId::OpenCode));
    assert!(config.has_profile_choice(ProviderId::Codex));
}

#[test]
fn on_adds_one_ollama_profile_per_provider() {
    let mut config = AgentProfilesConfig::default();
    assert!(config.set_ollama_enabled(true));
    assert!(!config.set_ollama_enabled(true));
    let expected: Vec<String> = OLLAMA_PROVIDERS
        .into_iter()
        .map(ollama_profile_id)
        .collect();
    assert_eq!(ollama_ids(&config), expected);
    assert!(config.has_profile_choice(ProviderId::OpenCode));
    assert!(!config.has_profile_choice(ProviderId::Pi));
    assert!(config.is_server_profile(Some("opencode:ollama")));
    assert!(!config.is_server_profile(Some("opencode-default")));
    let restarts = |provider, id| config.model_change_needs_restart(provider, Some(id));
    assert!(restarts(ProviderId::Claude, "claude:ollama"));
    assert!(!restarts(ProviderId::Claude, "claude-default"));
    assert!(!restarts(ProviderId::Codex, "codex:ollama"));
    assert!(!restarts(ProviderId::OpenCode, "opencode:ollama"));

    let profile = config.profile_by_id("claude:ollama");
    assert_eq!(profile.map(|p| p.label.as_str()), Some("Ollama"));
    assert!(profile.is_some_and(|p| !p.uses_api_key() && p.skips_account_usage()));
    assert_eq!(
        profile
            .and_then(|p| p.ollama.as_ref())
            .map(|o| o.host.as_str()),
        Some("http://127.0.0.1:11434")
    );
}

#[test]
fn turning_it_off_removes_the_profiles_and_resets_active_ones() -> Result<(), Box<dyn Error>> {
    let mut config = AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    config.set_active_profile(ProviderId::Codex, "codex:ollama")?;
    assert!(config.set_ollama_enabled(false));
    assert_eq!(ollama_ids(&config), Vec::<String>::new());
    assert_eq!(
        config
            .active_profile(ProviderId::Codex)
            .map(|p| p.id.as_str()),
        Some("codex-default")
    );
    // A stored chat on the removed Ollama profile of OpenCode uses its active profile.
    assert!(matches!(
        config.resolve_chat_profile(ProviderId::OpenCode, Some("opencode:ollama")),
        ChatProfile::Use(Some(profile)) if profile.id == "opencode-default"
    ));
    Ok(())
}

#[test]
fn host_and_last_model_reach_the_profiles() {
    let mut config = AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    assert!(config.set_ollama_host(" gpu-box:11434/ "));
    assert!(!config.set_ollama_host("gpu-box:11434/"));
    config.remember_server_model(Some("opencode:ollama"), "ollama/qwen3:4b");
    assert_eq!(config.ollama.last_model.as_deref(), Some("qwen3:4b"));
    let backend = config
        .profile_by_id("codex:ollama")
        .and_then(|p| p.ollama.clone());
    assert_eq!(
        backend.as_ref().map(|b| b.host.as_str()),
        Some("http://gpu-box:11434")
    );
    assert_eq!(backend.and_then(|b| b.model).as_deref(), Some("qwen3:4b"));
}

#[test]
fn ollama_profiles_cannot_be_deleted_or_use_an_api_key() {
    let mut config = AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    assert!(config.remove_profile("claude:ollama").is_err());
    assert!(
        config
            .set_profile_uses_api_key("claude:ollama", true)
            .is_err()
    );
}

#[test]
fn profiles_are_not_saved_but_come_back_on_load() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    let mut config = AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    config.set_active_profile(ProviderId::Claude, "claude:ollama")?;
    config.save_to(&path)?;

    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let saved_profiles = saved
        .get("profiles")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    assert_ne!(saved_profiles, Vec::<serde_json::Value>::new());
    assert!(saved_profiles.iter().all(|p| {
        p.get("ollama").is_none()
            && !p
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .contains(':')
    }));
    assert_eq!(
        saved.pointer("/ollama/enabled"),
        Some(&serde_json::Value::Bool(true))
    );

    let loaded = AgentProfilesConfig::load_from(&path);
    assert!(loaded.ollama.enabled);
    assert_eq!(
        loaded
            .active_profile(ProviderId::Claude)
            .map(|p| p.id.as_str()),
        Some("claude:ollama")
    );
    assert_eq!(loaded, config);
    Ok(())
}

#[test]
fn default_settings_are_not_written() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    AgentProfilesConfig::default().save_to(&path)?;
    assert!(!std::fs::read_to_string(&path)?.contains("ollama"));
    Ok(())
}
