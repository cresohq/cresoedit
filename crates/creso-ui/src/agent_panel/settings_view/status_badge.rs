//! Status line shown next to each provider CLI in the agent settings.

use creso_agents::CliStatus;

use crate::agent_panel::CliTaskProgress;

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
        let method = st.install_method.map_or("", |m| m.display_name());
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
    String::from("Not installed")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_agents::{CliStatus, InstallMethod, ProviderId};

    use super::format_cli_status_badge;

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
        assert_eq!(format_cli_status_badge(None, None, true), "Working…");
    }
}
