//! Status line and install/update command preview shown for each provider CLI in agent settings.

use creso_agents::{
    CLAUDE_CLI_DETECTED_DETAIL, CliStatus, InstallMethod, PI_CLI_DETECTED_DETAIL, ProviderId,
    install_unavailable, update_shell_command,
};

use crate::CliTaskProgress;

/// Status shown for a provider CLI whose first detection has not reported yet.
pub(crate) const DETECTING_LABEL: creso_i18n::Key = tr_key!("agents.shared.checking");

/// Formats version, install method, and update state of a provider CLI.
pub(super) fn format_cli_status_badge(
    status: Option<&CliStatus>,
    task: Option<&CliTaskProgress>,
    running: bool,
) -> String {
    if running {
        return task.map_or_else(
            || String::from(tr!("agents.shared.working")),
            creso_ui_agents::agent_panel::state::CliTaskProgress::action_label,
        );
    }
    if let Some(st) = status
        && st.is_installed()
    {
        let ver = st
            .version
            .as_deref()
            .unwrap_or_else(|| tr!("agents.status_badge.installed"));
        let method = st
            .install_method
            .map_or("", |method| creso_i18n::library_text(method.display_name()));
        let base = if method.is_empty() {
            ver.to_owned()
        } else {
            format!("{ver} · {method}")
        };
        return if st.needs_update() {
            st.latest_version.as_deref().map_or_else(
                || tr!("agents.status_badge.update_available", base),
                |latest| tr!("agents.status_badge.update_to", base, latest),
            )
        } else if st.update_available == Some(false) {
            tr!("agents.status_badge.up_to_date", base)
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
    String::from(tr!("agents.shared.not_installed"))
}

/// Formats the install or update description shown under a provider's status header.
pub(super) fn cli_command_preview(provider: ProviderId, status: Option<&CliStatus>) -> String {
    if let Some(st) = status.filter(|s| s.is_installed()) {
        if st.can_update_in_app() {
            if provider == ProviderId::Claude && st.install_method != Some(InstallMethod::Npm) {
                return String::from(tr!(
                    "agents.status_badge.updates_standalone_claude_agent_acp"
                ));
            }
            if provider == ProviderId::Pi && st.install_method != Some(InstallMethod::Npm) {
                return String::from(tr!(
                    "agents.status_badge.updates_standalone_pi_acp_adapter_from"
                ));
            }
            return tr!(
                "agents.status_badge.update_cmd",
                st = update_shell_command(provider, Some(st))
            );
        }
        return if st.install_method == Some(InstallMethod::SystemPackage) {
            String::from(tr!(
                "agents.status_badge.managed_by_your_system_package_manager"
            ))
        } else {
            String::from(tr!("agents.status_badge.update_this_installation_outside"))
        };
    }
    let Some(command) = provider.install_command() else {
        return install_unavailable(provider);
    };
    if provider == ProviderId::Claude {
        return String::from(tr!(
            "agents.status_badge.installs_standalone_claude_agent_acp"
        ));
    }
    if provider == ProviderId::Pi {
        return String::from(tr!(
            "agents.status_badge.installs_standalone_pi_acp_adapter"
        ));
    }
    tr!("agents.status_badge.install_cmd", command)
}

/// Label of a provider card's install button.
pub(super) fn install_button_label(
    provider: ProviderId,
    status: Option<&CliStatus>,
    running: bool,
) -> &'static str {
    if running {
        tr!("agents.shared.installing")
    } else if (provider == ProviderId::Claude
        && status.and_then(|s| s.detail.as_deref()) == Some(CLAUDE_CLI_DETECTED_DETAIL))
        || (provider == ProviderId::Pi
            && status.and_then(|s| s.detail.as_deref()) == Some(PI_CLI_DETECTED_DETAIL))
    {
        tr!("agents.status_badge.install_adapter")
    } else {
        tr!("agents.status_badge.install_cli")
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
