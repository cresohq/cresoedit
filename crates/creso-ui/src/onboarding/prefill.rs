//! Pure prefill logic for opening the setup wizard (first run or re-run by an existing user).

use std::collections::BTreeSet;
use std::path::Path;

use creso_agents::{AgentProfilesConfig, ProviderId};
use creso_core::{AppConfig, ShortcutStyle};

/// Whether the CresoEdit MCP server and "Let agents propose changes to CresoEdit" start checked
/// on a first run.
pub(crate) const FIRST_RUN_AGENT_ACCESS: (bool, bool) = (true, true);

/// Initial wizard values derived from existing configuration and installed extensions.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent starting values of the wizard's checkboxes"
)]
pub(crate) struct OnboardingPrefill {
    /// Current shortcut style (Linux).
    pub(crate) shortcut_style: ShortcutStyle,
    /// Current theme ID.
    pub(crate) theme_id: String,
    /// Current default coding-agent provider (`agents.json`).
    pub(crate) default_provider: ProviderId,
    /// Extension IDs already installed on this machine (never uninstalled by the wizard).
    pub(crate) installed_extension_ids: BTreeSet<String>,
    /// Number of saved CresoEdit Git profiles.
    pub(crate) saved_git_profile_count: usize,
    /// Display name of the currently open project folder, if any.
    pub(crate) open_project_name: Option<String>,
    /// macOS: whether the `cresoedit` Terminal command checkbox starts checked.
    pub(crate) install_shell_command: bool,
    /// Whether the built-in read-only CresoEdit MCP server checkbox starts checked.
    pub(crate) enable_cresoedit_mcp: bool,
    /// Whether "Let agents propose changes to CresoEdit" starts checked.
    pub(crate) enable_agent_setup: bool,
    /// Whether the wizard was opened manually by an existing user (**Help → Run Setup Again**).
    pub(crate) is_rerun: bool,
}

impl OnboardingPrefill {
    /// Builds the prefill snapshot for the wizard from existing config, agent profiles, installed
    /// extension IDs, and the open project root.
    #[must_use]
    pub(crate) fn from_state(
        config: &AppConfig,
        agent_profiles: &AgentProfilesConfig,
        installed_extension_ids: BTreeSet<String>,
        open_project_root: Option<&Path>,
        is_rerun: bool,
        is_macos: bool,
    ) -> Self {
        let open_project_name = open_project_root.map(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .map_or_else(|| path.display().to_string(), ToOwned::to_owned)
        });
        // A re-run keeps the existing choices.
        let (enable_cresoedit_mcp, enable_agent_setup) = if is_rerun {
            (config.cresoedit_mcp_server, config.agent_setup_changes)
        } else {
            FIRST_RUN_AGENT_ACCESS
        };
        Self {
            shortcut_style: config.shortcut_style,
            theme_id: config.theme_id.clone(),
            default_provider: agent_profiles.default_provider,
            installed_extension_ids,
            saved_git_profile_count: config.git_profiles.len(),
            open_project_name,
            // Only pre-check the shell-command install on a fresh macOS first run so re-running
            // setup does not unexpectedly ask for an administrator password.
            install_shell_command: is_macos && !is_rerun,
            enable_cresoedit_mcp,
            enable_agent_setup,
            is_rerun,
        }
    }

    /// Whether the user can toggle an extension checkbox in the wizard. Already-installed
    /// extensions stay installed and cannot be unchecked.
    #[must_use]
    pub(crate) fn can_toggle_extension(
        installed_ids: &BTreeSet<String>,
        extension_id: &str,
    ) -> bool {
        !installed_ids.contains(extension_id)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use creso_agents::{AgentProfilesConfig, ProviderId};
    use creso_core::{AppConfig, GitProfile, ShortcutStyle};

    use super::OnboardingPrefill;

    #[test]
    fn first_run_defaults_macos_shell_command_on_and_linux_off() {
        let config = AppConfig::default();
        let agents = AgentProfilesConfig::default();
        let mac =
            OnboardingPrefill::from_state(&config, &agents, BTreeSet::new(), None, false, true);
        assert!(mac.install_shell_command);
        assert!(mac.enable_cresoedit_mcp);
        assert!(mac.enable_agent_setup);
        assert!(!mac.is_rerun);

        let linux =
            OnboardingPrefill::from_state(&config, &agents, BTreeSet::new(), None, false, false);
        assert!(!linux.install_shell_command);
        assert!(linux.enable_cresoedit_mcp);
        assert_eq!(linux.shortcut_style, ShortcutStyle::Linux);
    }

    #[test]
    fn rerun_prefills_existing_choices_and_protects_installed_extensions() {
        let mut config = AppConfig {
            shortcut_style: ShortcutStyle::Macos,
            theme_id: String::from("tokyo-night"),
            cresoedit_mcp_server: false,
            agent_setup_changes: true,
            ..AppConfig::default()
        };
        config
            .git_profiles
            .push(GitProfile::new("Work", "Ada", "ada@example.com"));
        let mut agents = AgentProfilesConfig::default();
        agents.default_provider = ProviderId::Claude;
        let installed = BTreeSet::from([
            String::from("creso.tables"),
            String::from("creso.hex-editor"),
        ]);
        let prefill = OnboardingPrefill::from_state(
            &config,
            &agents,
            installed,
            Some(Path::new("/tmp/my-repo")),
            true,
            true,
        );

        assert!(prefill.is_rerun);
        assert!(!prefill.install_shell_command);
        assert!(!prefill.enable_cresoedit_mcp);
        assert!(prefill.enable_agent_setup);
        assert_eq!(prefill.shortcut_style, ShortcutStyle::Macos);
        assert_eq!(prefill.theme_id, "tokyo-night");
        assert_eq!(prefill.default_provider, ProviderId::Claude);
        assert_eq!(prefill.saved_git_profile_count, 1);
        assert_eq!(prefill.open_project_name.as_deref(), Some("my-repo"));
        assert!(!OnboardingPrefill::can_toggle_extension(
            &prefill.installed_extension_ids,
            "creso.tables"
        ));
        assert!(OnboardingPrefill::can_toggle_extension(
            &prefill.installed_extension_ids,
            "creso.joplin"
        ));
    }
}
