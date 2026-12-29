use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

use creso_agents::{API_KEY_ACCOUNT_LABEL, AccountProfile, AgentRunState, ProviderId};

use super::{ChatInfo, InfoChange};

fn profile(provider: ProviderId, use_api_key: bool) -> AccountProfile {
    AccountProfile {
        id: format!("{}-work", provider.as_str()),
        provider,
        label: String::from("Work"),
        account_hint: (!use_api_key).then(|| String::from("me@example.com")),
        config_dir: None,
        is_default: false,
        use_api_key,
        ollama: None,
        custom_server: None,
    }
}

fn chat(profile: &AccountProfile) -> ChatInfo {
    ChatInfo {
        profile_id: Some(profile.id.clone()),
        profile_label: profile.label.clone(),
        account_label: profile.account_hint.clone(),
        ..ChatInfo::new(
            String::from("chat"),
            PathBuf::from("/work"),
            profile.provider,
            String::from("Chat"),
        )
    }
}

#[test]
fn a_new_chat_follows_the_profile_default() {
    for use_api_key in [false, true] {
        let profile = profile(ProviderId::Claude, use_api_key);
        let session = chat(&profile);
        assert_eq!(session.api_key_choice, None);
        assert_eq!(session.uses_api_key(&profile), use_api_key);
        assert!(!session.overrides_api_key(&profile));
        assert_eq!(session.chat_profile(&profile), profile);
    }
}

#[test]
fn choosing_the_key_changes_the_chat_but_not_the_profile() {
    let profile = profile(ProviderId::Claude, false);
    let mut session = chat(&profile);
    session.usage.plan_label = Some(String::from("Max"));

    assert!(session.choose_api_key(&profile, true));
    assert!(!session.choose_api_key(&profile, true));
    assert!(session.uses_api_key(&profile) && session.overrides_api_key(&profile));
    assert!(session.chat_profile(&profile).uses_api_key());
    assert!(!profile.use_api_key);
    assert_eq!(
        session.account_label.as_deref(),
        Some(API_KEY_ACCOUNT_LABEL)
    );
    assert_eq!(session.usage.plan_label, None);

    assert!(session.choose_api_key(&profile, false));
    assert!(!session.uses_api_key(&profile) && !session.overrides_api_key(&profile));
    assert_eq!(session.account_label.as_deref(), Some("me@example.com"));
}

#[test]
fn a_key_profile_chat_can_use_the_sign_in() {
    let profile = profile(ProviderId::Claude, true);
    let mut session = chat(&profile);
    assert!(session.choose_api_key(&profile, false));
    assert!(!session.chat_profile(&profile).uses_api_key());
    assert_eq!(session.account_label, None);
}

#[test]
fn providers_without_keys_ignore_the_choice() {
    let profile = profile(ProviderId::Codex, false);
    let mut session = chat(&profile);
    assert!(!session.choose_api_key(&profile, true));
    assert_eq!(session.api_key_choice, None);
    assert!(!session.uses_api_key(&profile));
}

#[test]
fn a_change_of_every_part_reaches_the_copy() -> Result<(), Box<dyn Error>> {
    let old = chat(&profile(ProviderId::Claude, false));
    let mut new = chat(&profile(ProviderId::Codex, true));
    new.title = String::from("Renamed");
    new.run_state = AgentRunState::Working;
    new.turn_started_at = Some(Instant::now());
    new.prompt_queue.enqueue(String::from("Next"), Vec::new());

    let changes = new.changes_since(&old);
    assert!(changes.contains(&InfoChange::Title(String::from("Renamed"))));
    let sent = serde_json::to_string(&changes)?;
    let mut copy = old;
    for change in serde_json::from_str::<Vec<InfoChange>>(&sent)? {
        copy.apply(change);
    }
    assert_eq!(copy.changes_since(&new).len(), 0, "{copy:?}");
    Ok(())
}
