//! Status line and install/update command preview shown for each provider CLI in agent settings.

use creso_agents::{
    CLAUDE_CLI_DETECTED_DETAIL, CliStatus, InstallMethod, PI_CLI_DETECTED_DETAIL, ProviderId,
    install_unavailable, update_shell_command,
};

use crate::agent_panel::CliTaskProgress;

/// Status shown for a provider CLI whose first detection has not reported yet.
pub(crate) const DETECTING_LABEL: &str = "Checking…";

/// Formats version, install method, and update state of a provider CLI.
pub(super) fn format_cli_status_badge(
    status: Option<&CliStatus>,
    task: Option<&CliTaskProgress>,
    running: bool,
) -> String {
    if running {
        return task.map_or_else(|| String::from("Working…"), |t| t.action_label.clone());
    }
    if let Some(st) = status
        && st.is_installed()
    {
        let ver = st.version.as_deref().unwrap_or("installed");
        let method = st.install_method.map_or("", InstallMethod::display_name);
        let base = if method.is_empty() {
            ver.to_owned()
        } else {
            format!("{ver} · {method}")
        };
        return if st.needs_update() {
            st.latest_version.as_deref().map_or_else(
                || format!("{base} · update available"),
                |latest| format!("{base} · update to {latest}"),
            )
        } else if st.update_available == Some(false) {
            format!("{base} · up to date")
        } else {
            base
        };
    }
    if let Some(detail) = status
        .and_then(|st| st.detail.as_deref())
        .map(str::trim)
        .filter(|detail| !detail.is_empty() && *detail != "Not installed")
    {
        return detail.to_owned();
    }
    String::from("Not installed")
}

/// Formats the install or update description shown under a provider's status header.
pub(super) fn cli_command_preview(provider: ProviderId, status: Option<&CliStatus>) -> String {
    if let Some(st) = status.filter(|s| s.is_installed()) {
        if st.can_update_in_app() {
            if provider == ProviderId::Claude && st.install_method != Some(InstallMethod::Npm) {
                return String::from(
                    "Updates standalone claude-agent-acp from GitHub Releases (no npm required).",
                );
            }
            if provider == ProviderId::Pi && st.install_method != Some(InstallMethod::Npm) {
                return String::from(
                    "Updates standalone pi-acp adapter from the npm registry (no npm required).",
                );
            }
            return format!("Update cmd: {}", update_shell_command(provider, Some(st)));
        }
        return if st.install_method == Some(InstallMethod::SystemPackage) {
            String::from("Managed by your system package manager — update it outside CresoEdit.")
        } else {
            String::from("Update this installation outside CresoEdit.")
        };
    }
    let Some(command) = provider.install_command() else {
        return install_unavailable(provider);
    };
    if provider == ProviderId::Claude {
        return String::from(
            "Installs standalone claude-agent-acp from GitHub Releases (no npm required).",
        );
    }
    if provider == ProviderId::Pi {
        return String::from(
            "Installs standalone pi-acp adapter from the npm registry (no npm required).",
        );
    }
    format!("Install cmd: {command}")
}

/// Label of a provider card's install button.
pub(super) fn install_button_label(
    provider: ProviderId,
    status: Option<&CliStatus>,
    running: bool,
) -> &'static str {
    if running {
        "Installing…"
    } else if (provider == ProviderId::Claude
        && status.and_then(|s| s.detail.as_deref()) == Some(CLAUDE_CLI_DETECTED_DETAIL))
        || (provider == ProviderId::Pi
            && status.and_then(|s| s.detail.as_deref()) == Some(PI_CLI_DETECTED_DETAIL))
    {
        "Install Adapter"
    } else {
        "Install CLI"
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_agents::{CLAUDE_CLI_DETECTED_DETAIL, CliStatus, InstallMethod, ProviderId};

    use super::{cli_command_preview, format_cli_status_badge};

    #[test]
    fn describes_version_method_and_update_state() {
        let mut status = CliStatus {
            provider: ProviderId::Grok,
            binary_path: Some(PathBuf::from("/Users/test/.grok/bin/grok")),
            version: Some(String::from("1.0.99")),
            latest_version: Some(String::from("1.0.104")),
            update_available: Some(true),
            install_method: Some(InstallMethod::Standalone),
            healthy: true,
            detail: None,
        };
        assert_eq!(
            format_cli_status_badge(Some(&status), None, false),
            "1.0.99 · Official Installer · update to 1.0.104"
        );
        status.update_available = Some(false);
        assert_eq!(
            format_cli_status_badge(Some(&status), None, false),
            "1.0.99 · Official Installer · up to date"
        );
        status.binary_path = None;
        assert_eq!(
            format_cli_status_badge(Some(&status), None, false),
            "Not installed"
        );
        status.detail = Some(String::from(CLAUDE_CLI_DETECTED_DETAIL));
        assert_eq!(
            format_cli_status_badge(Some(&status), None, false),
            CLAUDE_CLI_DETECTED_DETAIL
        );
        assert_eq!(format_cli_status_badge(None, None, true), "Working…");
    }

    #[test]
    fn describes_system_package_and_claude_standalone_previews() {
        let agy_sys = CliStatus {
            provider: ProviderId::Antigravity,
            binary_path: Some(PathBuf::from("/usr/bin/agy")),
            version: Some(String::from("1.5.28")),
            latest_version: Some(String::from("1.5.29")),
            update_available: Some(true),
            install_method: Some(InstallMethod::SystemPackage),
            healthy: true,
            detail: None,
        };
        assert!(!agy_sys.can_update_in_app());
        assert!(
            cli_command_preview(ProviderId::Antigravity, Some(&agy_sys))
                .contains("system package manager")
        );
        assert!(cli_command_preview(ProviderId::Claude, None).contains("no npm required"));
    }
}
