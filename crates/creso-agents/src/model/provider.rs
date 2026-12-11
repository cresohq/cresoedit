use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Supported CLI agent providers integrated into CresoEdit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    /// Google Antigravity CLI (`agy acp`).
    Antigravity,
    /// `OpenAI` Codex CLI (`codex app-server`).
    Codex,
    /// Cursor Agent CLI (`agent acp`).
    Cursor,
    /// Claude Code through the Claude Agent SDK ACP adapter.
    Claude,
    /// `OpenCode` CLI (`opencode acp`).
    OpenCode,
    /// Pi coding agent through the `pi-acp` adapter.
    Pi,
    /// GitHub Copilot CLI (`copilot --acp --stdio`).
    Copilot,
    /// Qwen Code CLI (`qwen --acp`).
    Qwen,
    /// xAI Grok Build CLI (`grok agent stdio`).
    Grok,
}

/// Ordered list of all built-in CLI providers shown in setup and switchers.
pub const ALL_PROVIDERS: [ProviderId; 9] = [
    ProviderId::Antigravity,
    ProviderId::Codex,
    ProviderId::Cursor,
    ProviderId::Claude,
    ProviderId::OpenCode,
    ProviderId::Pi,
    ProviderId::Copilot,
    ProviderId::Qwen,
    ProviderId::Grok,
];

impl ProviderId {
    /// Stable lowercase identifier suitable for config keys and filenames.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Claude => "claude",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Copilot => "copilot",
            Self::Qwen => "qwen",
            Self::Grok => "grok",
        }
    }

    /// Human-readable provider display name.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Claude => "Claude Code",
            Self::OpenCode => "OpenCode",
            Self::Pi => "Pi",
            Self::Copilot => "Copilot",
            Self::Qwen => "Qwen Code",
            Self::Grok => "Grok",
        }
    }

    /// Compact 2-3 character badge shown in dense agent tabs.
    pub const fn short_badge(self) -> &'static str {
        match self {
            Self::Antigravity => "AGY",
            Self::Codex => "CDX",
            Self::Cursor => "CUR",
            Self::Claude => "CLD",
            Self::OpenCode => "OC",
            Self::Pi => "PI",
            Self::Copilot => "CP",
            Self::Qwen => "QW",
            Self::Grok => "GRK",
        }
    }

    /// Candidate binary executable names searched on `PATH` and standard install folders.
    pub const fn binary_names(self) -> &'static [&'static str] {
        match self {
            Self::Antigravity => &["agy"],
            Self::Codex => &["codex"],
            Self::Cursor => &["agent", "cursor-agent"],
            Self::Claude => &["claude-agent-acp"],
            Self::OpenCode => &["opencode"],
            Self::Pi => &["pi-acp"],
            Self::Copilot => &["copilot"],
            Self::Qwen => &["qwen"],
            Self::Grok => &["grok"],
        }
    }

    /// Optional environment variable allowing power users to pin a binary path.
    pub const fn env_override_var(self) -> &'static str {
        match self {
            Self::Antigravity => "AGY_BIN",
            Self::Codex => "CODEX_BIN",
            Self::Cursor => "CURSOR_AGENT_BIN",
            Self::Claude => "CLAUDE_AGENT_ACP_BIN",
            Self::OpenCode => "OPENCODE_BIN",
            Self::Pi => "PI_ACP_BIN",
            Self::Copilot => "COPILOT_BIN",
            Self::Qwen => "QWEN_BIN",
            Self::Grok => "GROK_BIN",
        }
    }

    /// Official shell installer command or release source shown in setup and executed by the
    /// in-app CLI installer.
    pub const fn install_shell_command(self) -> &'static str {
        match self {
            Self::Antigravity => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
            Self::Codex => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
            Self::Cursor => "curl -fsS https://cursor.com/install | bash",
            Self::Claude => {
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/latest"
            }
            Self::OpenCode => {
                "bash -o pipefail -c 'curl -fsSL https://opencode.ai/v2/install | bash -s -- --no-modify-path'"
            }
            Self::Pi => {
                r#"npm install -g --prefix "$HOME/.npm-global" @earendil-works/pi-coding-agent pi-acp"#
            }
            Self::Copilot => "curl -fsSL https://gh.io/copilot-install | bash",
            Self::Qwen => {
                "curl -fsSL https://qwen-code-assets.oss-cn-hangzhou.aliyuncs.com/installation/install-qwen-standalone.sh | bash"
            }
            Self::Grok => "curl -fsSL https://x.ai/cli/install.sh | bash",
        }
    }

    /// Human-readable description of the underlying protocol used to drive this CLI.
    pub const fn protocol_label(self) -> &'static str {
        match self {
            Self::Antigravity
            | Self::Cursor
            | Self::Claude
            | Self::OpenCode
            | Self::Pi
            | Self::Copilot
            | Self::Qwen
            | Self::Grok => "ACP (JSON-RPC 2.0)",
            Self::Codex => "App Server (JSON-RPC 2.0)",
        }
    }

    /// Whether the CLI supports isolated config directories for instant multi-account switching.
    pub const fn supports_isolated_profiles(self) -> bool {
        self.profile_env_var().is_some()
    }

    /// Environment variable used to isolate account state per profile, if supported.
    pub const fn profile_env_var(self) -> Option<&'static str> {
        match self {
            Self::Antigravity | Self::OpenCode | Self::Pi => None,
            Self::Codex => Some("CODEX_HOME"),
            Self::Cursor => Some("CURSOR_CONFIG_DIR"),
            Self::Claude => Some("CLAUDE_CONFIG_DIR"),
            Self::Copilot => Some("COPILOT_HOME"),
            Self::Qwen => Some("QWEN_HOME"),
            Self::Grok => Some("GROK_HOME"),
        }
    }

    /// Setup instructions for CLIs that require an interactive terminal for sign-in.
    pub const fn terminal_login_hint(self) -> Option<&'static str> {
        match self {
            Self::OpenCode => Some(
                "Choose an available free model without signing in. To connect a provider, run opencode auth login in a terminal.",
            ),
            Self::Pi => Some(
                "Configure a local model or run pi in a terminal and use /login to connect a model provider.",
            ),
            Self::Qwen => {
                Some("Run qwen in a terminal and use /auth to sign in or connect a model provider.")
            }
            _ => None,
        }
    }

    /// Whether CresoEdit can handle tool approval requests from this provider.
    pub const fn supports_tool_approval(self) -> bool {
        !matches!(self, Self::Pi)
    }

    /// Whether CresoEdit can retrieve live account quota/rate-limit windows for this provider
    /// (natively over Codex RPC, via `agy -p /usage`, or via the provider's usage endpoint).
    pub const fn supports_quota(self) -> bool {
        matches!(
            self,
            Self::Antigravity
                | Self::Codex
                | Self::Cursor
                | Self::Claude
                | Self::OpenCode
                | Self::Copilot
                | Self::Grok
        )
    }

    /// Web dashboard URL where the user can inspect full billing and usage details.
    pub const fn usage_dashboard_url(self) -> &'static str {
        match self {
            Self::Antigravity => "https://antigravity.google",
            Self::Codex => "https://chatgpt.com/codex/settings/usage",
            Self::Cursor => "https://cursor.com/dashboard?tab=usage",
            Self::Claude => "https://claude.ai/settings/usage",
            Self::OpenCode => "https://opencode.ai/docs/cli/providers/",
            Self::Pi => "https://pi.dev/",
            Self::Copilot => "https://github.com/settings/copilot",
            Self::Qwen => "https://github.com/QwenLM/qwen-code",
            Self::Grok => "https://console.x.ai",
        }
    }

    /// Returns the provider whose stored identifier ([`Self::as_str`]) is exactly `key`.
    ///
    /// Unlike [`Self::parse`], this accepts no aliases: it mirrors what serde reads from saved
    /// files, so `None` means the entry was written by a build that knows more providers.
    pub fn from_stored_key(key: &str) -> Option<Self> {
        ALL_PROVIDERS
            .into_iter()
            .find(|provider| provider.as_str() == key)
    }

    /// Parses a config / UI provider id (`claude`, `codex`, …).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "antigravity" | "agy" => Some(Self::Antigravity),
            "codex" => Some(Self::Codex),
            "cursor" => Some(Self::Cursor),
            "claude" | "claude-code" => Some(Self::Claude),
            "opencode" | "open-code" => Some(Self::OpenCode),
            "pi" | "pi-acp" => Some(Self::Pi),
            "copilot" | "copilot-cli" | "github-copilot" => Some(Self::Copilot),
            "qwen" | "qwen-code" => Some(Self::Qwen),
            "grok" | "grok-build" => Some(Self::Grok),
            _ => None,
        }
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// Detected installation mechanism for a provider CLI binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMethod {
    /// Installed via the official standalone script (e.g. `~/.local/bin`).
    Standalone,
    /// Installed via Homebrew (`/opt/homebrew` or `/usr/local/Cellar`).
    Homebrew,
    /// Installed globally via npm / pnpm / bun.
    Npm,
    /// Managed by an OS system package manager (e.g. `/usr/bin` via pacman, apt, dnf, Nix, Snap).
    SystemPackage,
    /// User-configured or custom path.
    Custom,
}

impl InstallMethod {
    /// Human-readable label shown in Settings.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Standalone => "Official Installer",
            Self::Homebrew => "Homebrew",
            Self::Npm => "npm",
            Self::SystemPackage => "System Package",
            Self::Custom => "Custom Path",
        }
    }
}

/// Snapshot of a provider CLI installation detected on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliStatus {
    /// Provider this status describes.
    pub provider: ProviderId,
    /// Resolved executable path, or `None` if not installed.
    pub binary_path: Option<PathBuf>,
    /// Reported CLI version string (`--version`), if probed successfully.
    pub version: Option<String>,
    /// Newest version reported by the provider's update channel, if known.
    pub latest_version: Option<String>,
    /// `Some(true)` when an update is available; `None` when the check was skipped or failed.
    pub update_available: Option<bool>,
    /// Detected package manager / installer origin.
    pub install_method: Option<InstallMethod>,
    /// Whether the binary is executable and responded cleanly to probing.
    pub healthy: bool,
    /// Optional diagnostic note or error hint.
    pub detail: Option<String>,
}

impl CliStatus {
    /// Returns `true` if a runnable binary was found on disk.
    pub const fn is_installed(&self) -> bool {
        self.binary_path.is_some()
    }

    /// Whether this installation can be updated from the app.
    pub fn can_update_in_app(&self) -> bool {
        if !self.is_installed() || self.install_method == Some(InstallMethod::SystemPackage) {
            return false;
        }
        match self.provider {
            ProviderId::Claude | ProviderId::Pi => matches!(
                self.install_method,
                Some(InstallMethod::Npm | InstallMethod::Standalone)
            ),
            ProviderId::OpenCode | ProviderId::Qwen => {
                self.install_method != Some(InstallMethod::Custom)
            }
            _ => true,
        }
    }

    /// Returns `true` when a newer CLI version is known to be available.
    pub const fn needs_update(&self) -> bool {
        matches!(self.update_available, Some(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_ids_round_trip_in_settings() -> serde_json::Result<()> {
        for provider in ALL_PROVIDERS {
            let encoded = serde_json::to_string(&provider)?;
            assert_eq!(encoded, format!("\"{}\"", provider.as_str()));
            assert_eq!(serde_json::from_str::<ProviderId>(&encoded)?, provider);
            assert_eq!(ProviderId::parse(provider.as_str()), Some(provider));
            assert_eq!(
                ProviderId::from_stored_key(provider.as_str()),
                Some(provider)
            );
        }
        assert_eq!(ProviderId::from_stored_key("claude-code"), None);
        assert_eq!(ProviderId::from_stored_key("future-agent"), None);
        Ok(())
    }

    #[test]
    fn new_providers_have_names_badges_and_profile_homes() {
        for (provider, name, badge, home) in [
            (ProviderId::Copilot, "Copilot", "CP", "COPILOT_HOME"),
            (ProviderId::Qwen, "Qwen Code", "QW", "QWEN_HOME"),
            (ProviderId::Grok, "Grok", "GRK", "GROK_HOME"),
        ] {
            assert_eq!(provider.display_name(), name);
            assert_eq!(provider.short_badge(), badge);
            assert_eq!(provider.profile_env_var(), Some(home));
            assert_eq!(provider.protocol_label(), "ACP (JSON-RPC 2.0)");
        }
        assert!(ProviderId::Qwen.terminal_login_hint().is_some());
        assert!(ProviderId::Copilot.terminal_login_hint().is_none());
        assert!(ProviderId::Grok.terminal_login_hint().is_none());
        assert_eq!(ProviderId::parse("qwen-code"), Some(ProviderId::Qwen));
    }
}
