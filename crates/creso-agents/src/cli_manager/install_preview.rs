//! What an in-app agent CLI install will run or download, shown to the user before it starts.

use super::claude_install::release::{CLAUDE_ACP_VERSION, RELEASES_BASE, current_asset_name};
use crate::ProviderId;

/// A description of one install, for the confirmation shown before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPreview {
    /// One or two sentences on what happens.
    pub summary: String,
    /// The exact shell command that will run, or the exact source that will be downloaded.
    pub command: String,
}

/// Why CresoEdit has no install for `provider` on this platform, and what to do instead.
#[must_use]
pub fn install_unavailable(provider: ProviderId) -> String {
    format!(
        "CresoEdit cannot install or update {} on Windows. Install a version with an .exe \
         yourself, then restart CresoEdit so that it is found on PATH.",
        provider.display_name()
    )
}

/// Describes what [`spawn_install_cli`](super::spawn_install_cli) will do for `provider`.
///
/// # Errors
///
/// Returns [`install_unavailable`] when CresoEdit cannot install `provider` on this platform.
pub fn install_preview(provider: ProviderId) -> Result<InstallPreview, String> {
    let command = provider
        .install_command()
        .ok_or_else(|| install_unavailable(provider))?;
    Ok(match provider {
        ProviderId::Claude => current_asset_name().map_or_else(
            || InstallPreview {
                summary: String::from(
                    "claude-agent-acp has no download for this platform. \
                     The install will stop without changing anything.",
                ),
                command: command.to_owned(),
            },
            |asset| InstallPreview {
                summary: format!(
                    "Downloads {asset} of the newest claude-agent-acp release (at least \
                     {CLAUDE_ACP_VERSION}) from GitHub, checks it against the SHA-256 GitHub \
                     lists for it, and installs it into ~/.local/share/claude-agent-acp{}.",
                    if cfg!(windows) {
                        ""
                    } else {
                        ", linked from ~/.local/bin"
                    }
                ),
                command: String::from(RELEASES_BASE),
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
            command: command.to_owned(),
        },
    })
}

#[cfg(test)]
mod tests {
    use crate::{ALL_PROVIDERS, ProviderId};

    use super::{InstallPreview, install_preview, install_unavailable};

    #[test]
    fn shell_installers_show_the_exact_command_that_runs() {
        for provider in ALL_PROVIDERS {
            if matches!(provider, ProviderId::Claude | ProviderId::Pi) {
                continue;
            }
            let expected = provider
                .install_command()
                .map(ToOwned::to_owned)
                .ok_or_else(|| install_unavailable(provider));
            assert_eq!(
                install_preview(provider).map(|preview| preview.command),
                expected
            );
        }
    }

    #[test]
    fn no_installer_uses_a_short_link() {
        for provider in ALL_PROVIDERS {
            let Ok(InstallPreview { command, .. }) = install_preview(provider) else {
                continue;
            };
            assert!(!command.contains("gh.io/"), "{command}");
            assert!(!command.contains("releases/latest"), "{command}");
        }
    }

    #[test]
    fn claude_preview_names_the_release_source_and_the_hash_check() -> Result<(), String> {
        let preview = install_preview(ProviderId::Claude)?;
        assert!(
            preview
                .command
                .starts_with("https://github.com/agentclientprotocol/")
        );
        if let Some(asset) = super::current_asset_name() {
            assert_eq!(preview.command, super::RELEASES_BASE);
            assert!(preview.summary.contains(asset));
            assert!(preview.summary.contains(super::CLAUDE_ACP_VERSION));
            assert!(preview.summary.contains("SHA-256"));
            // Windows runs the adapter from its install folder, next to the bundled claude.exe.
            assert_eq!(preview.summary.contains("~/.local/bin"), !cfg!(windows));
        }
        Ok(())
    }

    #[test]
    fn only_vendors_with_a_windows_executable_install_there() {
        let installable: Vec<_> = ALL_PROVIDERS
            .into_iter()
            .filter(|provider| provider.windows_install_command().is_some())
            .collect();
        for provider in [
            ProviderId::Antigravity,
            ProviderId::Codex,
            ProviderId::Claude,
            ProviderId::Grok,
        ] {
            assert!(installable.contains(&provider), "{provider}");
        }
        assert_eq!(installable.len(), 4);
    }

    #[cfg(not(windows))]
    #[test]
    fn pi_preview_mentions_the_integrity_check() -> Result<(), String> {
        let preview = install_preview(ProviderId::Pi)?;
        assert!(preview.summary.contains("sha512"));
        assert!(preview.command.starts_with("https://registry.npmjs.org/"));
        Ok(())
    }
}
