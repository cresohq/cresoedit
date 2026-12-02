//! Persistent Remote Companion settings (`[remote]` section in `config.toml`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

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
    /// Project root directories kept reachable in Remote Companion even without an open window.
    #[serde(default)]
    pub pinned_projects: Vec<PathBuf>,
}

impl Default for RemoteAccessConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_mode: RemoteBindMode::Lan,
            port: DEFAULT_REMOTE_PORT,
            public_url: String::new(),
            allow_approvals: true,
            pinned_projects: Vec::new(),
        }
    }
}

/// Normalizes a project root path for stable deduplication and lookup.
#[must_use]
pub fn canonicalize_project_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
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

    /// Returns `true` if `path` is currently pinned for always-available remote access.
    #[must_use]
    pub fn is_project_pinned(&self, path: &Path) -> bool {
        let target = canonicalize_project_path(path);
        self.pinned_projects
            .iter()
            .any(|existing| canonicalize_project_path(existing) == target)
    }

    /// Pins `path` for always-available remote access. Returns `true` if it was newly added.
    pub fn add_pinned_project(&mut self, path: &Path) -> bool {
        if path.as_os_str().is_empty() {
            return false;
        }
        let canonical = canonicalize_project_path(path);
        if self.is_project_pinned(&canonical) {
            return false;
        }
        self.pinned_projects.push(canonical);
        true
    }

    /// Removes `path` from always-available remote access. Returns `true` if an entry was removed.
    pub fn remove_pinned_project(&mut self, path: &Path) -> bool {
        let target = canonicalize_project_path(path);
        let before = self.pinned_projects.len();
        self.pinned_projects
            .retain(|existing| canonicalize_project_path(existing) != target);
        self.pinned_projects.len() != before
    }

    /// Clamps invalid port numbers, normalizes `public_url`, and deduplicates `pinned_projects`.
    pub fn sanitize(&mut self) {
        if self.port < MIN_REMOTE_PORT {
            self.port = DEFAULT_REMOTE_PORT;
        }
        self.public_url = self.public_url.trim().to_owned();

        let mut seen = HashSet::new();
        let mut deduped = Vec::with_capacity(self.pinned_projects.len());
        for raw in std::mem::take(&mut self.pinned_projects) {
            if raw.as_os_str().is_empty() {
                continue;
            }
            let key = canonicalize_project_path(&raw);
            if seen.insert(key.clone()) {
                deduped.push(key);
            }
        }
        self.pinned_projects = deduped;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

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
        assert_eq!(cfg.pinned_projects, Vec::<PathBuf>::new());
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
            pinned_projects: vec![
                PathBuf::from("/tmp/project-alpha"),
                PathBuf::from("/tmp/project-beta"),
            ],
        };
        let encoded = toml::to_string(&cfg)?;
        let decoded: RemoteAccessConfig = toml::from_str(&encoded)?;
        assert_eq!(decoded, cfg);
        Ok(())
    }

    #[test]
    fn legacy_toml_without_pinned_projects_defaults_empty() -> Result<(), Box<dyn std::error::Error>>
    {
        let raw = r#"
enabled = true
bind_mode = "lan"
port = 4789
public_url = ""
allow_approvals = true
"#;
        let decoded: RemoteAccessConfig = toml::from_str(raw)?;
        assert!(decoded.enabled);
        assert_eq!(decoded.pinned_projects, Vec::<PathBuf>::new());
        Ok(())
    }

    #[test]
    fn pinned_project_helpers_deduplicate_and_remove() {
        let mut cfg = RemoteAccessConfig::default();
        let p1 = PathBuf::from("/nonexistent/creso-alpha");
        let p2 = PathBuf::from("/nonexistent/creso-beta");

        assert!(!cfg.add_pinned_project(&PathBuf::new()));
        assert!(cfg.add_pinned_project(&p1));
        assert!(!cfg.add_pinned_project(&p1));
        assert!(cfg.add_pinned_project(&p2));
        assert!(cfg.is_project_pinned(&p1));
        assert!(cfg.is_project_pinned(&p2));
        assert_eq!(cfg.pinned_projects, vec![p1.clone(), p2.clone()]);

        assert!(cfg.remove_pinned_project(&p1));
        assert!(!cfg.remove_pinned_project(&p1));
        assert!(!cfg.is_project_pinned(&p1));
        assert_eq!(cfg.pinned_projects, vec![p2]);
    }

    #[test]
    fn sanitize_drops_empty_and_duplicate_pinned_projects() {
        let mut cfg = RemoteAccessConfig {
            pinned_projects: vec![
                PathBuf::new(),
                PathBuf::from("/nonexistent/a"),
                PathBuf::from("/nonexistent/b"),
                PathBuf::from("/nonexistent/a"),
            ],
            ..RemoteAccessConfig::default()
        };
        cfg.sanitize();
        assert_eq!(
            cfg.pinned_projects,
            vec![
                PathBuf::from("/nonexistent/a"),
                PathBuf::from("/nonexistent/b"),
            ]
        );
    }
}
