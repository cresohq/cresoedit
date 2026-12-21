use std::path::Path;

use super::{TaskCommand, install_unavailable, shell_quote};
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

/// Describes the command that will update `provider` given its current status, or why CresoEdit
/// cannot update it on this platform.
pub fn update_shell_command(provider: ProviderId, status: Option<&CliStatus>) -> String {
    update_command(provider, status).map_or_else(
        || install_unavailable(provider),
        |command| command.display(),
    )
}

/// The command that updates `provider` given its current status, or `None` when only its
/// installer could and there is none for this platform.
pub(super) fn update_command(
    provider: ProviderId,
    status: Option<&CliStatus>,
) -> Option<TaskCommand> {
    let method = status.and_then(|s| s.install_method);
    let package_manager = match (provider, method) {
        (ProviderId::Claude, Some(InstallMethod::Npm)) => {
            Some(npm_adapter_update(CLAUDE_NPM_INSTALL_COMMAND, status))
        }
        (ProviderId::Pi, _) => Some(npm_adapter_update(provider.install_shell_command(), status)),
        (ProviderId::Copilot, Some(InstallMethod::Homebrew)) => {
            Some(String::from("brew upgrade --cask copilot-cli"))
        }
        (ProviderId::Copilot, Some(InstallMethod::Npm)) => {
            Some(String::from("npm install -g @github/copilot@latest"))
        }
        (ProviderId::Qwen, Some(InstallMethod::Homebrew)) => {
            Some(String::from("brew upgrade qwen-code"))
        }
        (ProviderId::Qwen, Some(InstallMethod::Npm)) => {
            Some(String::from("npm install -g @qwen-code/qwen-code@latest"))
        }
        (ProviderId::Codex, Some(InstallMethod::Homebrew)) => {
            Some(String::from("brew upgrade --cask codex"))
        }
        (ProviderId::Codex, Some(InstallMethod::Npm)) => {
            Some(String::from("npm update -g @openai/codex"))
        }
        _ => None,
    };
    if let Some(script) = package_manager {
        return Some(TaskCommand::Shell(script));
    }
    let self_update: Option<&'static [&'static [&'static str]]> = match provider {
        ProviderId::OpenCode => Some(&[&["upgrade"]]),
        ProviderId::Antigravity
        | ProviderId::Cursor
        | ProviderId::Grok
        | ProviderId::Copilot
        | ProviderId::Codex => Some(&[&["update"]]),
        // No self-update: the installer replaces the installation.
        ProviderId::Claude | ProviderId::Pi | ProviderId::Qwen => None,
    };
    match (self_update, status.and_then(|s| s.binary_path.as_deref())) {
        (Some(attempts), Some(binary)) => Some(TaskCommand::program(binary, attempts)),
        _ => provider
            .install_command()
            .map(|script| TaskCommand::Shell(script.to_owned())),
    }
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
