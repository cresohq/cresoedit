use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::error::Error;
use std::hash::Hasher;
use std::path::PathBuf;

use creso_agents::{ALL_PROVIDERS, AgentProfilesConfig, AgentRunState, CliStatus, ProviderId};

use super::{SwitchContext, chat_switch_options, hash_session_switch_state};
use crate::agent_panel::AgentSessionState;

fn installed(providers: &[ProviderId]) -> BTreeMap<ProviderId, CliStatus> {
    providers
        .iter()
        .map(|&provider| {
            let status = CliStatus {
                provider,
                binary_path: Some(PathBuf::from("/bin/agent")),
                version: None,
                latest_version: None,
                update_available: None,
                install_method: None,
                healthy: true,
                detail: None,
            };
            (provider, status)
        })
        .collect()
}

fn only_enabled(profiles: &mut AgentProfilesConfig, enabled: &[ProviderId]) {
    for provider in ALL_PROVIDERS {
        profiles.set_provider_enabled(provider, enabled.contains(&provider));
    }
}

fn chat(provider: ProviderId, profile_id: Option<&str>) -> AgentSessionState {
    let mut chat = AgentSessionState::new(
        1,
        String::from("chat"),
        PathBuf::from("/tmp/project"),
        provider,
        None,
        None,
        String::from("Chat"),
    );
    chat.profile_id = profile_id.map(ToOwned::to_owned);
    chat.run_state = AgentRunState::Idle;
    chat
}

#[test]
fn a_claude_chat_lists_its_accounts_the_key_choice_and_other_providers()
-> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let mut profiles = AgentProfilesConfig::default();
    let work = profiles.add_isolated_profile(ProviderId::Claude, "Work", root.path())?;
    let home = profiles.add_isolated_profile(ProviderId::Claude, "Home", root.path())?;
    only_enabled(
        &mut profiles,
        &[ProviderId::Claude, ProviderId::Codex, ProviderId::Pi],
    );
    // Pi is enabled but not installed; Cursor is installed but not enabled.
    let cli = installed(&[ProviderId::Claude, ProviderId::Codex, ProviderId::Cursor]);
    let context = SwitchContext {
        profiles: &profiles,
        cli_statuses: &cli,
        api_key_stored: Some(false),
        now: std::time::SystemTime::now(),
    };
    let session = chat(ProviderId::Claude, Some(&work.id));

    let options = chat_switch_options(&session, context);
    let accounts: Vec<_> = options
        .accounts
        .iter()
        .map(|a| (a.id.as_str(), a.current))
        .collect();
    let expected: Vec<_> = profiles
        .profiles_for(ProviderId::Claude)
        .into_iter()
        .map(|p| (p.id.as_str(), p.id == work.id))
        .collect();
    assert_eq!(accounts, expected);
    assert!(accounts.contains(&(home.id.as_str(), false)));
    let key = options.api_key.ok_or("Claude accounts offer the API key")?;
    assert!(!key.uses_api_key);
    assert!(!key.key_available);
    assert_eq!(key.key_label, "API key (none stored)");
    let providers: Vec<_> = options.providers.iter().map(|p| p.provider).collect();
    assert_eq!(providers, vec![ProviderId::Codex]);
    assert!(options.can_switch);
    Ok(())
}

#[test]
fn busy_chats_and_providers_without_accounts_offer_less() {
    let mut profiles = AgentProfilesConfig::default();
    only_enabled(&mut profiles, &[ProviderId::Pi, ProviderId::Codex]);
    let cli = installed(&[ProviderId::Pi, ProviderId::Codex]);
    let context = SwitchContext {
        profiles: &profiles,
        cli_statuses: &cli,
        api_key_stored: None,
        now: std::time::SystemTime::now(),
    };
    let mut session = chat(ProviderId::Pi, None);
    session.run_state = AgentRunState::Working;

    let options = chat_switch_options(&session, context);
    assert_eq!(options.accounts, Vec::new());
    assert_eq!(options.api_key, None);
    assert_eq!(options.providers.len(), 1);
    assert!(!options.can_switch);
}

#[test]
fn the_fingerprint_follows_account_key_and_busy_changes() {
    let fingerprint = |session: &AgentSessionState, stored: Option<bool>| {
        let profiles = AgentProfilesConfig::default();
        let cli = BTreeMap::new();
        let context = SwitchContext {
            profiles: &profiles,
            cli_statuses: &cli,
            api_key_stored: stored,
            now: std::time::SystemTime::now(),
        };
        let mut hasher = DefaultHasher::new();
        context.hash(&mut hasher);
        hash_session_switch_state(session, &mut hasher);
        hasher.finish()
    };
    let mut session = chat(ProviderId::Claude, Some("a"));
    let base = fingerprint(&session, None);
    assert_eq!(base, fingerprint(&session, None));
    assert_ne!(base, fingerprint(&session, Some(true)));
    session.profile_id = Some(String::from("b"));
    let switched = fingerprint(&session, None);
    assert_ne!(base, switched);
    session.api_key_choice = Some(true);
    assert_ne!(switched, fingerprint(&session, None));
    session.api_key_choice = None;
    session.rewinding = true;
    assert_ne!(switched, fingerprint(&session, None));
}
