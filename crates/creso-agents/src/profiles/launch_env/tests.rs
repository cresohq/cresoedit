use std::error::Error;
use std::path::{Path, PathBuf};

use crate::{
    API_KEY_ACCOUNT_LABEL, AccountProfile, AgentError, AgentProfilesConfig, ApiKey,
    CredentialStore, ProviderId,
};

const KEY: &str = "sk-ant-api03-stored";
const VAR: &str = "ANTHROPIC_API_KEY";

fn profile(provider: ProviderId, use_api_key: bool) -> AccountProfile {
    AccountProfile {
        id: format!("{}-work", provider.as_str()),
        provider,
        label: String::from("Work"),
        account_hint: None,
        config_dir: Some(PathBuf::from("/profiles/work")),
        is_default: false,
        use_api_key,
        ollama: None,
    }
}

fn store_with_key(dir: &Path) -> Result<CredentialStore, AgentError> {
    let store = CredentialStore::new(dir);
    store.store(ProviderId::Claude, &ApiKey::new(KEY)?)?;
    Ok(store)
}

fn value<'a>(env: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    env.iter()
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
        .collect()
}

#[test]
fn api_key_profile_gets_the_stored_key_after_the_run_env() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = store_with_key(dir.path())?;
    let run_env = vec![
        (String::from(VAR), String::from("from-run-env")),
        (String::from("RUST_LOG"), String::from("debug")),
    ];
    let env = AgentProfilesConfig::launch_env(
        Some(&profile(ProviderId::Claude, true)),
        Path::new("/work"),
        &run_env,
        Some(&store),
    )?;
    assert_eq!(value(&env, VAR), [KEY]);
    assert_eq!(env.last().map(|(key, _)| key.as_str()), Some(VAR));
    assert_eq!(value(&env, "CLAUDE_CONFIG_DIR"), ["/profiles/work"]);
    assert_eq!(value(&env, "RUST_LOG"), ["debug"]);
    Ok(())
}

#[test]
fn other_profiles_and_providers_get_no_key() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = store_with_key(dir.path())?;
    let cwd = Path::new("/work");
    let mut codex = profile(ProviderId::Codex, false);
    codex.use_api_key = true;
    for candidate in [
        Some(profile(ProviderId::Claude, false)),
        Some(codex),
        Some(profile(ProviderId::Cursor, true)),
        None,
    ] {
        let env = AgentProfilesConfig::launch_env(candidate.as_ref(), cwd, &[], Some(&store))?;
        assert!(value(&env, VAR).is_empty(), "{candidate:?}");
        assert!(!env.iter().any(|(_, value)| value == KEY));
    }
    Ok(())
}

#[test]
fn subscription_profile_keeps_a_key_from_the_run_env() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = store_with_key(dir.path())?;
    let run_env = vec![(String::from(VAR), String::from("from-run-env"))];
    let env = AgentProfilesConfig::launch_env(
        Some(&profile(ProviderId::Claude, false)),
        Path::new("/work"),
        &run_env,
        Some(&store),
    )?;
    assert_eq!(value(&env, VAR), ["from-run-env"]);
    Ok(())
}

#[test]
fn missing_key_fails_the_launch() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let api = profile(ProviderId::Claude, true);
    let empty = CredentialStore::new(dir.path());
    for store in [Some(&empty), None] {
        let result = AgentProfilesConfig::launch_env(Some(&api), Path::new("/work"), &[], store);
        assert!(matches!(
            result,
            Err(AgentError::MissingApiKey(ProviderId::Claude))
        ));
    }
    Ok(())
}

#[test]
fn remote_agents_never_receive_the_key() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = store_with_key(dir.path())?;
    let env = AgentProfilesConfig::launch_env(
        Some(&profile(ProviderId::Claude, true)),
        Path::new("ssh://build-host/home/me/project"),
        &[],
        Some(&store),
    )?;
    assert_eq!(value(&env, VAR), [] as [&str; 0]);
    Ok(())
}

#[test]
fn key_is_sent_only_to_local_api_key_agents() {
    let api = profile(ProviderId::Claude, true);
    let local = Path::new("/work");
    assert!(AgentProfilesConfig::sends_api_key(Some(&api), local));
    assert!(!AgentProfilesConfig::sends_api_key(
        Some(&api),
        Path::new("ssh://build-host/home/me/project")
    ));
    assert!(!AgentProfilesConfig::sends_api_key(
        Some(&profile(ProviderId::Claude, false)),
        local
    ));
    assert!(!AgentProfilesConfig::sends_api_key(None, local));
}

#[test]
fn toggling_the_api_key_updates_flag_and_hint() -> Result<(), AgentError> {
    let mut config = AgentProfilesConfig::default();
    let id = "claude-default";
    if let Some(profile) = config.profiles.iter_mut().find(|p| p.id == id) {
        profile.account_hint = Some(String::from("me@example.com"));
    }
    assert!(config.set_profile_uses_api_key(id, true)?);
    assert!(!config.set_profile_uses_api_key(id, true)?);
    let profile = config.profile_by_id(id);
    assert!(profile.is_some_and(AccountProfile::uses_api_key));
    assert_eq!(
        profile.and_then(|p| p.account_hint.as_deref()),
        Some(API_KEY_ACCOUNT_LABEL)
    );
    assert!(config.set_profile_uses_api_key(id, false)?);
    let profile = config.profile_by_id(id);
    assert!(profile.is_some_and(|p| !p.use_api_key && p.account_hint.is_none()));
    assert!(matches!(
        config.set_profile_uses_api_key("codex-default", true),
        Err(AgentError::Unsupported(_))
    ));
    assert!(matches!(
        config.set_profile_uses_api_key("missing", true),
        Err(AgentError::InvalidProfile(_))
    ));
    Ok(())
}

#[test]
fn flag_is_omitted_from_agents_json_until_set() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agents.json");
    let mut config = AgentProfilesConfig::default();
    config.save_to(&path)?;
    assert!(!std::fs::read_to_string(&path)?.contains("use_api_key"));
    config.set_profile_uses_api_key("claude-default", true)?;
    config.save_to(&path)?;
    let saved = std::fs::read_to_string(&path)?;
    assert!(saved.contains("\"use_api_key\": true"));
    assert!(!saved.contains(KEY));
    let loaded = AgentProfilesConfig::load_from(&path);
    assert!(
        loaded
            .profile_by_id("claude-default")
            .is_some_and(AccountProfile::uses_api_key)
    );
    Ok(())
}
