use std::path::Path;

use super::shell_quote;
use crate::{CliStatus, InstallMethod, ProviderId};

/// Legacy npm install/update command used when `claude-agent-acp` was installed via npm.
const CLAUDE_NPM_INSTALL_COMMAND: &str =
    r#"npm install -g --prefix "$HOME/.npm-global" @agentclientprotocol/claude-agent-acp"#;

/// Directories owned by OS system package managers (pacman, apt, dnf, Nix, Snap).
const SYSTEM_PACKAGE_PREFIXES: [&str; 10] = [
    "/usr/bin/",
    "/usr/sbin/",
    "/usr/lib/",
    "/usr/lib64/",
    "/usr/libexec/",
    "/usr/share/",
    "/bin/",
    "/sbin/",
    "/nix/store/",
    "/snap/",
];

/// Infers how a CLI binary was installed based on its canonical path.
pub(crate) fn infer_install_method(path: &Path, is_custom: bool) -> InstallMethod {
    if is_custom {
        return InstallMethod::Custom;
    }
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy();
    // Homebrew formulas of npm packages (e.g. `qwen-code`) keep a `node_modules` tree in the Cellar.
    if text.contains("/Cellar/") || text.contains("/Caskroom/") {
        InstallMethod::Homebrew
    } else if text.contains("node_modules") {
        InstallMethod::Npm
    } else if text.contains("/opt/homebrew/") {
        InstallMethod::Homebrew
    } else if text.contains(".npm") || text.contains(".nvm") {
        InstallMethod::Npm
    } else if SYSTEM_PACKAGE_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
    {
        InstallMethod::SystemPackage
    } else {
        InstallMethod::Standalone
    }
}

/// Returns the shell command that will be executed to update `provider` given its current status.
pub fn update_shell_command(provider: ProviderId, status: Option<&CliStatus>) -> String {
    match provider {
        ProviderId::Antigravity | ProviderId::Cursor | ProviderId::OpenCode | ProviderId::Grok => {
            let subcommand = if provider == ProviderId::OpenCode {
                "upgrade"
            } else {
                "update"
            };
            self_update_or_install(provider, status, subcommand)
        }
        ProviderId::Claude => match status.and_then(|s| s.install_method) {
            Some(InstallMethod::Npm) => npm_adapter_update(CLAUDE_NPM_INSTALL_COMMAND, status),
            _ => provider.install_shell_command().to_owned(),
        },
        ProviderId::Pi => npm_adapter_update(provider.install_shell_command(), status),
        ProviderId::Copilot => match status.and_then(|s| s.install_method) {
            Some(InstallMethod::Homebrew) => String::from("brew upgrade --cask copilot-cli"),
            Some(InstallMethod::Npm) => String::from("npm install -g @github/copilot@latest"),
            Some(
                InstallMethod::Standalone | InstallMethod::SystemPackage | InstallMethod::Custom,
            )
            | None => self_update_or_install(provider, status, "update"),
        },
        ProviderId::Qwen => match status.and_then(|s| s.install_method) {
            Some(InstallMethod::Homebrew) => String::from("brew upgrade qwen-code"),
            Some(InstallMethod::Npm) => String::from("npm install -g @qwen-code/qwen-code@latest"),
            // Qwen Code has no self-update: the standalone installer replaces the bundle.
            Some(
                InstallMethod::Standalone | InstallMethod::SystemPackage | InstallMethod::Custom,
            )
            | None => provider.install_shell_command().to_owned(),
        },
        ProviderId::Codex => match status.and_then(|s| s.install_method) {
            Some(InstallMethod::Homebrew) => String::from("brew upgrade --cask codex"),
            Some(InstallMethod::Npm) => String::from("npm update -g @openai/codex"),
            Some(
                InstallMethod::Standalone | InstallMethod::SystemPackage | InstallMethod::Custom,
            )
            | None => self_update_or_install(provider, status, "update"),
        },
    }
}

/// Runs the CLI's own update subcommand, or the installer when no binary is known.
fn self_update_or_install(
    provider: ProviderId,
    status: Option<&CliStatus>,
    subcommand: &str,
) -> String {
    status.and_then(|s| s.binary_path.as_ref()).map_or_else(
        || provider.install_shell_command().to_owned(),
        |bin| format!("{} {subcommand}", shell_quote(&bin.display().to_string())),
    )
}

fn npm_adapter_update(command: &str, status: Option<&CliStatus>) -> String {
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
mod tests;
