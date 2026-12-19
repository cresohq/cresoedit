//! What an in-app agent CLI install will run or download, shown to the user before it starts.

use super::claude_install::release::{CLAUDE_ACP_VERSION, current_release_asset};
use crate::ProviderId;

/// A description of one install, for the confirmation shown before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPreview {
    /// One or two sentences on what happens.
    pub summary: String,
    /// The exact shell command that will run, or the exact source that will be downloaded.
    pub command: String,
}

/// Describes what [`spawn_install_cli`](super::spawn_install_cli) will do for `provider`.
#[must_use]
pub fn install_preview(provider: ProviderId) -> InstallPreview {
    match provider {
        ProviderId::Claude => current_release_asset().map_or_else(
            || InstallPreview {
                summary: format!(
                    "claude-agent-acp {CLAUDE_ACP_VERSION} has no download for this platform. \
                     The install will stop without changing anything."
                ),
                command: provider.install_shell_command().to_owned(),
            },
            |asset| InstallPreview {
                summary: format!(
                    "Downloads claude-agent-acp {CLAUDE_ACP_VERSION} from GitHub, checks it \
                     against the SHA-256 {}, and installs it into \
                     ~/.local/share/claude-agent-acp{}.",
                    asset.sha256,
                    if cfg!(windows) {
                        ""
                    } else {
                        ", linked from ~/.local/bin"
                    }
                ),
                command: asset.url(),
            },
        ),
        ProviderId::Pi => InstallPreview {
            summary: String::from(
                "Downloads pi-acp and its dependencies from the npm registry, checks each package \
                 against the registry's sha512 integrity hash, and installs it into \
                 ~/.local/share/pi-acp, linked from ~/.local/bin. Needs Node.js.",
            ),
            command: String::from("https://registry.npmjs.org/pi-acp"),
        },
        ProviderId::Antigravity
        | ProviderId::Codex
        | ProviderId::Cursor
        | ProviderId::OpenCode
        | ProviderId::Copilot
        | ProviderId::Qwen
        | ProviderId::Grok => InstallPreview {
            summary: format!(
                "Runs the official {} installer with this command:",
                provider.display_name()
            ),
            command: provider.install_shell_command().to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use crate::{ALL_PROVIDERS, ProviderId};

    use super::install_preview;

    #[test]
    fn shell_installers_show_the_exact_command_that_runs() {
        for provider in ALL_PROVIDERS {
            if matches!(provider, ProviderId::Claude | ProviderId::Pi) {
                continue;
            }
            let preview = install_preview(provider);
            assert_eq!(preview.command, provider.install_shell_command());
        }
    }

    #[test]
    fn no_installer_uses_a_short_link() {
        for provider in ALL_PROVIDERS {
            let command = install_preview(provider).command;
            assert!(!command.contains("gh.io/"), "{command}");
            assert!(!command.contains("releases/latest"), "{command}");
        }
    }

    #[test]
    fn claude_preview_names_the_pinned_download_and_its_hash() {
        let preview = install_preview(ProviderId::Claude);
        assert!(
            preview
                .command
                .starts_with("https://github.com/agentclientprotocol/")
        );
        assert!(preview.summary.contains(super::CLAUDE_ACP_VERSION));
        if let Some(asset) = super::current_release_asset() {
            assert_eq!(preview.command, asset.url());
            assert!(preview.summary.contains(asset.sha256));
            // Windows runs the adapter from its install folder, next to the bundled claude.exe.
            assert_eq!(preview.summary.contains("~/.local/bin"), !cfg!(windows));
        }
    }

    #[test]
    fn pi_preview_mentions_the_integrity_check() {
        let preview = install_preview(ProviderId::Pi);
        assert!(preview.summary.contains("sha512"));
        assert!(preview.command.starts_with("https://registry.npmjs.org/"));
    }
}
