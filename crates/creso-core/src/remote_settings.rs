//! Persistent Remote Companion settings (`[remote]` section in `config.toml`).

use serde::{Deserialize, Serialize};

/// Default TCP port for the local remote companion server.
pub const DEFAULT_REMOTE_PORT: u16 = 4789;

/// Minimum allowed TCP port for the remote companion server.
pub const MIN_REMOTE_PORT: u16 = 1024;

/// Network interface mode for the local remote companion server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteBindMode {
    /// Listen on all local interfaces (`0.0.0.0`) so phones on the same Wi-Fi/LAN can connect
    /// directly without needing nginx or Tailscale.
    #[default]
    Lan,
    /// Listen only on loopback (`127.0.0.1`) for use behind a local reverse proxy (nginx,
    /// Tailscale Serve, Cloudflare Tunnel, or SSH tunnel).
    Localhost,
}

impl RemoteBindMode {
    /// IPv4 bind address string corresponding to this mode.
    #[must_use]
    pub const fn bind_addr(self) -> &'static str {
        match self {
            Self::Lan => "0.0.0.0",
            Self::Localhost => "127.0.0.1",
        }
    }

    /// Short display label shown in Settings.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Lan => "Local Network (LAN)",
            Self::Localhost => "Localhost Only (Reverse Proxy)",
        }
    }
}

/// User preferences controlling the optional mobile Remote Companion server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteAccessConfig {
    /// Whether the remote companion HTTP/WebSocket server is active (default: `false`).
    pub enabled: bool,
    /// Interface binding mode (`lan` = `0.0.0.0`, `localhost` = `127.0.0.1`).
    pub bind_mode: RemoteBindMode,
    /// TCP port to listen on (default: `4789`).
    pub port: u16,
    /// Optional external base URL used in pairing QR codes (e.g. `https://creso.example.com`
    /// when exposed through a local nginx reverse proxy or Tailscale Serve).
    pub public_url: String,
    /// Whether paired mobile clients may approve or reject agent permission and plan requests.
    pub allow_approvals: bool,
}

impl Default for RemoteAccessConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_mode: RemoteBindMode::Lan,
            port: DEFAULT_REMOTE_PORT,
            public_url: String::new(),
            allow_approvals: true,
        }
    }
}

impl RemoteAccessConfig {
    /// Returns the trimmed `public_url` if non-empty and starting with `http://` or `https://`.
    #[must_use]
    pub fn normalized_public_url(&self) -> Option<String> {
        let trimmed = self.public_url.trim().trim_end_matches('/');
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            Some(trimmed.to_owned())
        } else {
            None
        }
    }

    /// Clamps invalid port numbers and normalizes whitespace in `public_url`.
    pub fn sanitize(&mut self) {
        if self.port < MIN_REMOTE_PORT {
            self.port = DEFAULT_REMOTE_PORT;
        }
        self.public_url = self.public_url.trim().to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_REMOTE_PORT, RemoteAccessConfig, RemoteBindMode};

    #[test]
    fn defaults_are_disabled_and_lan_ready() {
        let cfg = RemoteAccessConfig::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.bind_mode, RemoteBindMode::Lan);
        assert_eq!(cfg.bind_mode.bind_addr(), "0.0.0.0");
        assert_eq!(cfg.port, DEFAULT_REMOTE_PORT);
        assert!(cfg.allow_approvals);
        assert_eq!(cfg.normalized_public_url(), None);
    }

    #[test]
    fn public_url_normalization_accepts_http_and_https_only() {
        let mut cfg = RemoteAccessConfig {
            public_url: String::from("  https://creso.home.arpa/  "),
            ..RemoteAccessConfig::default()
        };
        assert_eq!(
            cfg.normalized_public_url().as_deref(),
            Some("https://creso.home.arpa")
        );

        cfg.public_url = String::from("javascript:alert(1)");
        assert_eq!(cfg.normalized_public_url(), None);

        cfg.port = 80;
        cfg.sanitize();
        assert_eq!(cfg.port, DEFAULT_REMOTE_PORT);
    }

    #[test]
    fn round_trips_via_toml() -> Result<(), Box<dyn std::error::Error>> {
        let cfg = RemoteAccessConfig {
            enabled: true,
            bind_mode: RemoteBindMode::Localhost,
            port: 5123,
            public_url: String::from("https://creso.example.com"),
            allow_approvals: false,
        };
        let encoded = toml::to_string(&cfg)?;
        let decoded: RemoteAccessConfig = toml::from_str(&encoded)?;
        assert_eq!(decoded, cfg);
        Ok(())
    }
}
