use std::error::Error;

use crate::custom_server::{CUSTOM_SERVER_PROVIDERS, custom_server_profile_id};
use crate::{
    AccountProfile, AgentError, AgentProfilesConfig, ChatProfile, ProviderId, ServerCheck,
};

const URL: &str = "http://127.0.0.1:1234";

fn server_ids(config: &AgentProfilesConfig) -> Vec<String> {
    config
        .profiles
        .iter()
        .filter(|profile| profile.custom_server.is_some())
        .map(|profile| profile.id.clone())
        .collect()
}

#[test]
fn no_server_means_no_profiles_and_no_choice() {
    let config = AgentProfilesConfig::default();
    assert_eq!(config.custom_servers, Vec::new());
    assert_eq!(server_ids(&config), Vec::<String>::new());
    assert!(!config.has_profile_choice(ProviderId::OpenCode));
}

#[test]
fn every_server_adds_a_profile_per_agent() -> Result<(), AgentError> {
    let mut config = AgentProfilesConfig::default();
    let id = config.save_custom_server(None, " LM Studio ", URL)?;
    assert_eq!(id, "lm-studio");
    let expected: Vec<_> = CUSTOM_SERVER_PROVIDERS
        .iter()
        .map(|&provider| custom_server_profile_id(provider, "lm-studio"))
        .collect();
    assert_eq!(server_ids(&config), expected);
    let profile = config.profile_by_id("opencode:server-lm-studio");
    assert_eq!(profile.map(|p| p.label.as_str()), Some("LM Studio"));
    assert_eq!(
        profile.and_then(AccountProfile::server_url),
        Some("http://127.0.0.1:1234/v1")
    );
    assert!(profile.is_some_and(|p| p.is_model_server() && p.skips_account_usage()));
    assert!(config.is_server_profile(Some("codex:server-lm-studio")));
    for (provider, id, restarts) in [
        (ProviderId::Codex, "codex:server-lm-studio", true),
        (ProviderId::Claude, "claude:server-lm-studio", true),
        (ProviderId::OpenCode, "opencode:server-lm-studio", false),
        (ProviderId::Codex, "codex-default", false),
    ] {
        let needed = config.model_change_needs_restart(provider, Some(id));
        assert_eq!(needed, restarts, "{id}");
    }
    assert!(config.has_profile_choice(ProviderId::OpenCode));
    assert!(!config.has_profile_choice(ProviderId::Pi));

    // The account that was active stays active.
    assert_eq!(
        config
            .active_profile(ProviderId::Codex)
            .map(|p| p.id.as_str()),
        Some("codex-default")
    );
    config.save_custom_server(None, "Workstation", "workstation:8080")?;
    assert_eq!(server_ids(&config).len(), expected.len() * 2);
    Ok(())
}

#[test]
fn names_are_unique_and_ids_stay_when_a_server_is_renamed() -> Result<(), AgentError> {
    let mut config = AgentProfilesConfig::default();
    let first = config.save_custom_server(None, "Box", URL)?;
    for name in ["box", "", " ", "ollama", "a\nb"] {
        assert!(
            config.save_custom_server(None, name, URL).is_err(),
            "{name}"
        );
    }
    let too_long = "x".repeat(41);
    assert!(config.save_custom_server(None, &too_long, URL).is_err());
    assert!(config.save_custom_server(None, "Other", "ftp://x").is_err());
    assert_eq!(config.custom_servers.len(), 1);

    assert_eq!(config.save_custom_server(Some(&first), "Rig", URL)?, first);
    let second = config.save_custom_server(None, "Box", URL)?;
    assert_eq!(second, "box-2");
    assert!(
        config
            .save_custom_server(Some("gone"), "Gone", URL)
            .is_err()
    );
    Ok(())
}

fn check(responses_api: Option<bool>, messages_api: Option<bool>) -> ServerCheck {
    ServerCheck {
        models: Vec::new(),
        responses_api,
        messages_api,
    }
}

#[test]
fn a_server_without_the_messages_api_has_no_claude_account() -> Result<(), AgentError> {
    let mut config = AgentProfilesConfig::default();
    let id = config.save_custom_server(None, "Box", URL)?;
    let base_url = "http://127.0.0.1:1234/v1";
    assert!(config.profile_by_id("claude:server-box").is_some());
    assert!(config.set_custom_server_apis(&id, base_url, &check(Some(true), Some(false))));
    assert!(config.profile_by_id("claude:server-box").is_none());
    assert!(config.profile_by_id("codex:server-box").is_some());

    // A check that could not tell keeps what an earlier one found.
    assert!(!config.set_custom_server_apis(&id, base_url, &check(None, None)));
    assert!(config.profile_by_id("claude:server-box").is_none());

    // The server was updated and has it now.
    assert!(config.set_custom_server_apis(&id, base_url, &check(None, Some(true))));
    assert!(config.profile_by_id("claude:server-box").is_some());
    Ok(())
}

#[test]
fn servers_saved_before_claude_could_use_them_get_an_account() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    AgentProfilesConfig::default().save_to(&path)?;
    let mut saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let root = saved.as_object_mut().ok_or("expected an object")?;
    root.insert(
        String::from("custom_servers"),
        serde_json::json!([{
            "id": "box",
            "name": "Box",
            "base_url": "http://127.0.0.1:1234/v1",
            "responses_api": false,
            "last_model": "qwen3-4b",
        }]),
    );
    std::fs::write(&path, saved.to_string())?;

    let config = AgentProfilesConfig::load_from(&path);
    let server = config.custom_server("box").ok_or("expected the server")?;
    assert_eq!(server.messages_api, None);
    assert_eq!(server.responses_api, Some(false));
    assert!(config.profile_by_id("codex:server-box").is_none());
    let claude = config.profile_by_id("claude:server-box");
    assert_eq!(
        claude.and_then(|p| p.custom_server.as_ref()?.model.as_deref()),
        Some("qwen3-4b")
    );
    Ok(())
}

#[test]
fn a_server_without_the_responses_api_has_no_codex_account() -> Result<(), AgentError> {
    let mut config = AgentProfilesConfig::default();
    let id = config.save_custom_server(None, "Box", URL)?;
    let base_url = "http://127.0.0.1:1234/v1";
    let found = check(Some(false), None);
    assert!(!config.set_custom_server_apis(&id, "http://old/v1", &found));
    assert!(config.set_custom_server_apis(&id, base_url, &found));
    assert!(!config.set_custom_server_apis(&id, base_url, &found));
    assert!(config.profile_by_id("codex:server-box").is_none());
    assert!(config.profile_by_id("qwen:server-box").is_some());

    // Another address may offer it: ask again.
    config.save_custom_server(Some(&id), "Box", "http://127.0.0.1:8080")?;
    assert_eq!(
        config.custom_server(&id).map(|s| s.responses_api),
        Some(None)
    );
    assert!(config.profile_by_id("codex:server-box").is_some());
    Ok(())
}

#[test]
fn removing_a_server_resets_active_profiles_and_moves_its_chats() -> Result<(), AgentError> {
    let mut config = AgentProfilesConfig::default();
    let id = config.save_custom_server(None, "Box", URL)?;
    config.set_active_profile(ProviderId::Codex, "codex:server-box")?;
    assert!(config.remove_profile("codex:server-box").is_err());
    assert!(config.remove_custom_server(&id));
    assert!(!config.remove_custom_server(&id));
    assert_eq!(server_ids(&config), Vec::<String>::new());
    assert_eq!(
        config
            .active_profile(ProviderId::Codex)
            .map(|p| p.id.as_str()),
        Some("codex-default")
    );
    let vanished = Some("codex:server-box");
    assert!(config.has_vanished_server_profile(ProviderId::Codex, vanished));
    assert!(!config.has_vanished_server_profile(ProviderId::Copilot, vanished));
    assert!(matches!(
        config.resolve_chat_profile(ProviderId::Codex, vanished),
        ChatProfile::Use(Some(profile)) if profile.id == "codex-default"
    ));
    Ok(())
}

#[test]
fn picked_models_are_remembered_per_server() -> Result<(), AgentError> {
    let mut config = AgentProfilesConfig::default();
    let first = config.save_custom_server(None, "One", URL)?;
    let second = config.save_custom_server(None, "Two", "two:8080")?;
    config.remember_server_model(Some("copilot:server-one"), "cresoedit-server/a/b");
    config.remember_server_model(Some("qwen:server-two"), "c(openai)");
    config.remember_server_model(Some("codex-default"), "gpt-5.5");
    let last = |id: &str| config.custom_server(id)?.last_model.clone();
    assert_eq!(last(&first).as_deref(), Some("a/b"));
    assert_eq!(last(&second).as_deref(), Some("c"));
    assert_eq!(config.ollama.last_model, None);
    let backend = config.profile_by_id("codex:server-one");
    assert_eq!(
        backend.and_then(|p| p.custom_server.as_ref()?.model.as_deref()),
        Some("a/b")
    );
    Ok(())
}

#[test]
fn the_saved_file_holds_the_servers_but_no_profiles_or_keys() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    let mut config = AgentProfilesConfig::default();
    config.save_to(&path)?;
    assert!(!std::fs::read_to_string(&path)?.contains("custom_server"));

    let id = config.save_custom_server(None, "Box", URL)?;
    assert!(config.set_custom_server_has_key(&id, true));
    assert!(!config.set_custom_server_has_key(&id, true));
    config.save_to(&path)?;
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    assert_eq!(
        saved.get("custom_servers"),
        Some(&serde_json::json!([{
            "id": "box",
            "name": "Box",
            "base_url": "http://127.0.0.1:1234/v1",
            "has_api_key": true,
        }]))
    );
    assert!(!saved.to_string().contains(":server-"));

    let loaded = AgentProfilesConfig::load_from(&path);
    assert_eq!(loaded.custom_servers, config.custom_servers);
    assert_eq!(server_ids(&loaded), server_ids(&config));
    Ok(())
}
