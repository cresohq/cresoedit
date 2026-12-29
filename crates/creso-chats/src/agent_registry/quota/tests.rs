use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use creso_agents::{AccountProfile, ProviderId, UsageSnapshot, UsageWindow};

use super::sync_sibling_quota;
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::WorkspaceAgentRuntime;

fn make_profile(id: &str, provider: ProviderId) -> AccountProfile {
    AccountProfile {
        id: id.to_owned(),
        provider,
        label: id.to_owned(),
        account_hint: None,
        config_dir: None,
        is_default: id.ends_with("default"),
        use_api_key: false,
        ollama: None,
        custom_server: None,
    }
}

fn make_session(
    local_id: u64,
    cwd: &Path,
    provider: ProviderId,
    profile: Option<&AccountProfile>,
    parked: bool,
) -> AgentSessionState {
    let mut session = AgentSessionState::new(
        local_id,
        format!("{}-{local_id}", provider.as_str()),
        cwd.to_path_buf(),
        provider,
        profile,
        None,
        String::from("Chat"),
    );
    if parked {
        session.mark_parked();
    }
    session
}

#[test]
fn sync_sibling_quota_propagates_to_same_provider_and_profile_only() -> Result<(), Box<dyn Error>> {
    let cwd_a = PathBuf::from("/workspace/a");
    let cwd_b = PathBuf::from("/workspace/b");
    let claude_p1 = make_profile("claude-default", ProviderId::Claude);
    let claude_p2 = make_profile("claude-work", ProviderId::Claude);
    let codex_p1 = make_profile("claude-default", ProviderId::Codex);

    let mut source = make_session(1, &cwd_a, ProviderId::Claude, Some(&claude_p1), false);
    source.account_label = Some(String::from("alice@example.com (Pro)"));
    source.usage = UsageSnapshot {
        input_tokens: 500,
        quota_windows: vec![UsageWindow {
            label: String::from("5h Window"),
            used_percent: 42.0,
            reset_at: Some(String::from("4102444800")),
        }],
        plan_label: Some(String::from("Pro")),
        ..UsageSnapshot::default()
    };

    let mut sibling_same_ws = make_session(2, &cwd_a, ProviderId::Claude, Some(&claude_p1), true);
    sibling_same_ws.usage.input_tokens = 9_999;

    let other_profile = make_session(3, &cwd_a, ProviderId::Claude, Some(&claude_p2), true);
    let other_provider = make_session(4, &cwd_a, ProviderId::Codex, Some(&codex_p1), true);
    let sibling_other_ws = make_session(5, &cwd_b, ProviderId::Claude, Some(&claude_p1), true);

    let mut rt_a = WorkspaceAgentRuntime::new(&cwd_a, false);
    rt_a.sessions
        .extend([source, sibling_same_ws, other_profile, other_provider]);
    let mut rt_b = WorkspaceAgentRuntime::new(&cwd_b, false);
    rt_b.sessions.push(sibling_other_ws);

    let mut workspaces = BTreeMap::from([(cwd_a.clone(), rt_a), (cwd_b.clone(), rt_b)]);
    let modified = sync_sibling_quota(&mut workspaces, &cwd_a, 1);

    assert_eq!(modified.len(), 2);
    assert!(modified.contains(&cwd_a));
    assert!(modified.contains(&cwd_b));

    let sib_a = workspaces
        .get(&cwd_a)
        .and_then(|rt| rt.session(2))
        .ok_or("sibling a exists")?;
    assert_eq!(sib_a.usage.input_tokens, 9_999);
    assert_eq!(sib_a.usage.quota_windows.len(), 1);
    assert_eq!(sib_a.usage.plan_label.as_deref(), Some("Pro"));
    assert_eq!(
        sib_a.account_label.as_deref(),
        Some("alice@example.com (Pro)")
    );

    let other_p = workspaces
        .get(&cwd_a)
        .and_then(|rt| rt.session(3))
        .ok_or("other profile exists")?;
    assert_eq!(other_p.usage.quota_windows.len(), 0);

    let other_prov = workspaces
        .get(&cwd_a)
        .and_then(|rt| rt.session(4))
        .ok_or("other provider exists")?;
    assert_eq!(other_prov.usage.quota_windows.len(), 0);

    let sib_b = workspaces
        .get(&cwd_b)
        .and_then(|rt| rt.session(5))
        .ok_or("sibling b exists")?;
    assert_eq!(sib_b.usage.quota_windows.len(), 1);

    // Repeating with identical quota reports zero modified workspaces (no spurious notifies).
    assert_eq!(
        sync_sibling_quota(&mut workspaces, &cwd_a, 1),
        Vec::<PathBuf>::new()
    );
    Ok(())
}

#[test]
fn a_chat_on_the_api_key_gets_no_subscription_quota_from_its_siblings() -> Result<(), Box<dyn Error>>
{
    let cwd = PathBuf::from("/workspace/a");
    let profile = make_profile("claude-default", ProviderId::Claude);
    let mut source = make_session(1, &cwd, ProviderId::Claude, Some(&profile), false);
    source.usage.plan_label = Some(String::from("Max"));
    let mut on_key = make_session(2, &cwd, ProviderId::Claude, Some(&profile), true);
    assert!(on_key.choose_api_key(&profile, true));

    let mut rt = WorkspaceAgentRuntime::new(&cwd, false);
    rt.sessions.extend([source, on_key]);
    let mut workspaces = BTreeMap::from([(cwd.clone(), rt)]);
    assert_eq!(
        sync_sibling_quota(&mut workspaces, &cwd, 1),
        Vec::<PathBuf>::new()
    );
    let on_key = workspaces
        .get(&cwd)
        .and_then(|rt| rt.session(2))
        .ok_or("chat on the key exists")?;
    assert_eq!(on_key.usage.plan_label, None);
    assert_eq!(on_key.account_label.as_deref(), Some("API key"));
    Ok(())
}
