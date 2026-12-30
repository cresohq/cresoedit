use std::path::PathBuf;

use creso_agents::{AccountProfile, AgentProfilesConfig, ProviderId};

use super::{choose_installed, not_installed, resolve_profile, resolve_start};
use crate::args::ChatOptions;
use crate::chat_settings::ChatMode;

fn config_with_work_profile() -> AgentProfilesConfig {
    let mut config = AgentProfilesConfig::default();
    config.profiles.push(AccountProfile {
        id: String::from("codex-work"),
        provider: ProviderId::Codex,
        label: String::from("Work"),
        account_hint: None,
        config_dir: Some(PathBuf::from("/tmp/codex-work")),
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    });
    config
}

#[test]
fn resolve_profile_finds_by_id_and_label() -> Result<(), String> {
    let config = config_with_work_profile();
    let by_id = resolve_profile(&config, ProviderId::Codex, Some("codex-work"))?;
    assert_eq!(by_id.as_ref().map(|p| p.id.as_str()), Some("codex-work"));

    let by_label = resolve_profile(&config, ProviderId::Codex, Some("work"))?;
    assert_eq!(by_label.as_ref().map(|p| p.id.as_str()), Some("codex-work"));
    Ok(())
}

#[test]
fn missing_or_cross_provider_profile_returns_error() {
    let config = config_with_work_profile();
    let err = resolve_profile(&config, ProviderId::Codex, Some("does-not-exist"))
        .err()
        .unwrap_or_default();
    assert!(err.contains("not found"), "{err}");
    assert!(err.contains("codex-default"), "{err}");

    let cross = resolve_profile(&config, ProviderId::Claude, Some("codex-work"))
        .err()
        .unwrap_or_default();
    assert!(cross.contains("not found"), "{cross}");

    let empty = resolve_profile(&config, ProviderId::Codex, Some("   "))
        .err()
        .unwrap_or_default();
    assert!(empty.contains("empty"), "{empty}");
}

#[test]
fn ambiguous_profile_label_returns_error() {
    let mut config = config_with_work_profile();
    config.profiles.push(AccountProfile {
        id: String::from("codex-work-2"),
        provider: ProviderId::Codex,
        label: String::from("work"),
        account_hint: None,
        config_dir: Some(PathBuf::from("/tmp/codex-work-2")),
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    });
    let err = resolve_profile(&config, ProviderId::Codex, Some("Work"))
        .err()
        .unwrap_or_default();
    assert!(err.contains("ambiguous"), "{err}");
}

#[test]
fn a_missing_agent_names_the_way_on_windows() {
    for (provider, part) in [
        (ProviderId::Codex, "Run `irm https://chatgpt.com/codex/"),
        (ProviderId::Claude, "local\\share\\claude-agent-acp`"),
        (ProviderId::Cursor, "does not work on Windows"),
    ] {
        let text = not_installed(provider, true);
        assert!(text.contains(part), "{text}");
    }
}

#[test]
fn an_installed_agent_starts_when_the_default_one_is_missing() {
    use ProviderId::{Antigravity, Claude, Codex, Cursor};
    let mut config = AgentProfilesConfig::default();
    config.set_default_provider(Antigravity);
    assert!(config.set_provider_enabled(Cursor, false));
    let plain = ChatOptions::default;
    let named = ChatOptions {
        provider: Some(Antigravity),
        ..plain()
    };
    let plans = ChatOptions {
        mode: Some(ChatMode::Plan),
        ..plain()
    };
    let with_model = ChatOptions {
        model: Some(String::from("m")),
        ..plain()
    };
    let with_profile = ChatOptions {
        profile: Some(String::from("p")),
        ..plain()
    };
    for (name, opts, installed, expected) in [
        (
            "the default",
            plain(),
            &[Antigravity, Claude][..],
            Antigravity,
        ),
        ("another one", plain(), &[Claude], Claude),
        ("one that is on", plain(), &[Cursor, Claude], Claude),
        ("none", plain(), &[], Antigravity),
        ("asked for", named, &[Claude], Antigravity),
        ("one with a plan mode", plans, &[Codex, Claude], Claude),
        ("its model", with_model, &[Claude], Antigravity),
        ("its account", with_profile, &[Claude], Antigravity),
    ] {
        let chosen = choose_installed(&opts, &config, |provider| installed.contains(&provider));
        assert_eq!(chosen, expected, "{name}");
    }
}

#[test]
fn only_claude_starts_in_plan_mode() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bin = dir.path().join(if cfg!(windows) {
        "fake-codex.exe"
    } else {
        "fake-codex"
    });
    std::fs::write(&bin, "#!/bin/sh\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))?;
    }
    let mut config = config_with_work_profile();
    config.custom_binaries.insert(ProviderId::Codex, bin);
    let mut opts = ChatOptions {
        provider: Some(ProviderId::Codex),
        profile: Some(String::from("Work")),
        mode: Some(ChatMode::Auto),
        ..ChatOptions::default()
    };
    let (provider, profile) = resolve_start(&opts, &config)?;
    assert_eq!(provider, ProviderId::Codex);
    assert_eq!(
        profile.map(|profile| profile.id).as_deref(),
        Some("codex-work")
    );
    opts.mode = Some(ChatMode::Plan);
    assert_eq!(
        resolve_start(&opts, &config).err().as_deref(),
        Some("Codex has no plan mode. Available: ask, auto, full-auto.")
    );
    Ok(())
}
