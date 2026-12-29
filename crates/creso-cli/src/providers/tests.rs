use std::path::PathBuf;

use creso_agents::{AccountProfile, AgentProfilesConfig, ApprovalMode, ProviderId};

use super::{resolve_launch_spec, resolve_profile};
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
fn launch_spec_always_forces_ask_approval_mode() -> Result<(), Box<dyn std::error::Error>> {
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

    let mut config = AgentProfilesConfig::default();
    config.approval_mode = ApprovalMode::AutoApprove;
    config.custom_binaries.insert(ProviderId::Codex, bin);
    let mut opts = ChatOptions {
        provider: Some(ProviderId::Codex),
        model: Some(String::from("gpt-5.4")),
        ..ChatOptions::default()
    };
    let spec = resolve_launch_spec(&opts, &config, dir.path())?;
    assert_eq!(spec.approval_mode, ApprovalMode::Ask);
    assert_eq!(spec.initial_model.as_deref(), Some("gpt-5.4"));

    opts.mode = Some(ChatMode::Auto);
    let spec = resolve_launch_spec(&opts, &config, dir.path())?;
    assert_eq!(spec.approval_mode, ApprovalMode::Auto);
    opts.mode = Some(ChatMode::Plan);
    assert_eq!(
        resolve_launch_spec(&opts, &config, dir.path()).err(),
        Some(String::from(
            "Codex has no plan mode. Available: ask, auto, full-auto."
        ))
    );
    Ok(())
}
