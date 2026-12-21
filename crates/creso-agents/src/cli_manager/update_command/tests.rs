use std::path::PathBuf;

use super::*;

#[test]
fn new_providers_update_the_detected_installation() {
    let pi = CliStatus {
        provider: ProviderId::Pi,
        binary_path: Some(PathBuf::from("/custom npm/bin/pi-acp")),
        install_method: Some(InstallMethod::Npm),
        version: None,
        latest_version: None,
        update_available: None,
        healthy: true,
        detail: None,
    };
    assert!(pi.can_update_in_app());
    assert_eq!(
        update_shell_command(pi.provider, Some(&pi)),
        "npm install -g --prefix '/custom npm' @earendil-works/pi-coding-agent pi-acp"
    );

    let opencode = CliStatus {
        provider: ProviderId::OpenCode,
        binary_path: Some(PathBuf::from("/opt/homebrew/bin/opencode")),
        install_method: Some(InstallMethod::Homebrew),
        ..pi
    };
    assert!(opencode.can_update_in_app());
    assert_eq!(
        update_shell_command(opencode.provider, Some(&opencode)),
        "'/opt/homebrew/bin/opencode' upgrade"
    );
}

#[test]
fn copilot_qwen_and_grok_update_through_the_detected_method() {
    let status = |provider, path: &str, method| CliStatus {
        provider,
        binary_path: Some(PathBuf::from(path)),
        install_method: Some(method),
        version: None,
        latest_version: None,
        update_available: None,
        healthy: true,
        detail: None,
    };
    // The installer, or why there is none for this platform.
    let installer = |provider: ProviderId| {
        provider
            .install_command()
            .map_or_else(|| install_unavailable(provider), ToOwned::to_owned)
    };
    let qwen_installer = installer(ProviderId::Qwen);
    for (provider, path, method, expected) in [
        (
            ProviderId::Copilot,
            "/opt/homebrew/bin/copilot",
            InstallMethod::Homebrew,
            "brew upgrade --cask copilot-cli",
        ),
        (
            ProviderId::Copilot,
            "/usr/local/bin/copilot",
            InstallMethod::Npm,
            "npm install -g @github/copilot@latest",
        ),
        (
            ProviderId::Copilot,
            "/Users/test/.local/bin/copilot",
            InstallMethod::Standalone,
            "'/Users/test/.local/bin/copilot' update",
        ),
        (
            ProviderId::Qwen,
            "/opt/homebrew/bin/qwen",
            InstallMethod::Homebrew,
            "brew upgrade qwen-code",
        ),
        (
            ProviderId::Qwen,
            "/usr/local/bin/qwen",
            InstallMethod::Npm,
            "npm install -g @qwen-code/qwen-code@latest",
        ),
        (
            ProviderId::Qwen,
            "/Users/test/.local/bin/qwen",
            InstallMethod::Standalone,
            qwen_installer.as_str(),
        ),
        (
            ProviderId::Grok,
            "/Users/test/.grok/bin/grok",
            InstallMethod::Standalone,
            "'/Users/test/.grok/bin/grok' update",
        ),
    ] {
        let status = status(provider, path, method);
        assert!(status.can_update_in_app(), "{provider} via {method:?}");
        assert_eq!(update_shell_command(provider, Some(&status)), expected);
    }

    let custom_qwen = status(ProviderId::Qwen, "/x/qwen", InstallMethod::Custom);
    assert!(!custom_qwen.can_update_in_app());
    for provider in [ProviderId::Copilot, ProviderId::Qwen, ProviderId::Grok] {
        assert_eq!(update_shell_command(provider, None), installer(provider));
    }

    let system_agy = status(
        ProviderId::Antigravity,
        "/usr/bin/agy",
        InstallMethod::SystemPackage,
    );
    assert!(!system_agy.can_update_in_app());

    let claude_standalone = status(
        ProviderId::Claude,
        "/home/test/.local/bin/claude-agent-acp",
        InstallMethod::Standalone,
    );
    assert!(claude_standalone.can_update_in_app());

    let claude_npm = status(
        ProviderId::Claude,
        "/home/test/.npm-global/bin/claude-agent-acp",
        InstallMethod::Npm,
    );
    assert!(claude_npm.can_update_in_app());
    assert_eq!(
        update_shell_command(ProviderId::Claude, Some(&claude_npm)),
        "npm install -g --prefix '/home/test/.npm-global' @agentclientprotocol/claude-agent-acp"
    );

    let claude_system = status(
        ProviderId::Claude,
        "/usr/bin/claude-agent-acp",
        InstallMethod::SystemPackage,
    );
    assert!(!claude_system.can_update_in_app());
}
