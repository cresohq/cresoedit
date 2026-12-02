use std::path::Path;

use super::shell_quote;
use crate::{CliStatus, InstallMethod, ProviderId};

/// Returns the shell command that will be executed to update `provider` given its current status.
pub fn update_shell_command(provider: ProviderId, status: Option<&CliStatus>) -> String {
    match provider {
        ProviderId::Antigravity | ProviderId::Cursor | ProviderId::OpenCode => {
            let subcommand = if provider == ProviderId::OpenCode {
                "upgrade"
            } else {
                "update"
            };
            status.and_then(|s| s.binary_path.as_ref()).map_or_else(
                || provider.install_shell_command().to_owned(),
                |bin| format!("{} {subcommand}", shell_quote(&bin.display().to_string())),
            )
        }
        ProviderId::Claude | ProviderId::Pi => npm_adapter_update(provider, status),
        ProviderId::Codex => match status.and_then(|s| s.install_method) {
            Some(InstallMethod::Homebrew) => String::from("brew upgrade --cask codex"),
            Some(InstallMethod::Npm) => String::from("npm update -g @openai/codex"),
            Some(InstallMethod::Standalone | InstallMethod::Custom) | None => {
                status.and_then(|s| s.binary_path.as_ref()).map_or_else(
                    || provider.install_shell_command().to_owned(),
                    |bin| format!("{} update", shell_quote(&bin.display().to_string())),
                )
            }
        },
    }
}

fn npm_adapter_update(provider: ProviderId, status: Option<&CliStatus>) -> String {
    let command = provider.install_shell_command();
    status
        .filter(|s| s.install_method == Some(InstallMethod::Npm))
        .and_then(|s| s.binary_path.as_deref())
        .and_then(Path::parent)
        .filter(|bin| bin.ends_with("bin"))
        .and_then(Path::parent)
        .map_or_else(
            || command.to_owned(),
            |prefix| {
                command.replacen(
                    r#""$HOME/.npm-global""#,
                    &shell_quote(&prefix.display().to_string()),
                    1,
                )
            },
        )
}

#[cfg(test)]
mod tests {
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
}
