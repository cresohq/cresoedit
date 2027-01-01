//! Persistent Remote Companion settings (`[remote]` section in `config.toml`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The relay of Smart Connect that everybody may use (`smart-relay/`).
pub const SMART_RELAY: &str = "https://relay.creso.dev";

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
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a switch of the settings"
)]
pub struct RemoteAccessConfig {
    /// Whether the remote companion HTTP/WebSocket server is active (default: `false`).
    pub enabled: bool,
    /// Whether devices that are paired from now on may be connected with each other. On for new
    /// setups; a settings file without it is from a version that did not ask, so it is off there.
    #[serde(default)]
    pub connect_devices: bool,
    /// Whether phones reach the chats while no `CresoEdit` is open: the chat manager keeps running.
    pub stay_reachable: bool,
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
    /// Smart Connect: reach paired computers, and be reached, across networks. `None` while nobody
    /// decided, which is the same as off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart_connect: Option<bool>,
    /// The address of a relay of the user's own for it. Empty: [`SMART_RELAY`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub smart_connect_relay: String,
}

impl Default for RemoteAccessConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            connect_devices: true,
            stay_reachable: false,
            bind_mode: RemoteBindMode::Lan,
            port: DEFAULT_REMOTE_PORT,
            public_url: String::new(),
            allow_approvals: true,
            pinned_projects: Vec::new(),
            smart_connect: None,
            smart_connect_relay: String::new(),
        }
    }
}

/// Normalizes a project root path for stable deduplication and lookup.
#[must_use]
pub fn canonicalize_project_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

impl RemoteAccessConfig {
    /// The settings where a file that exists says nothing about the Remote Companion.
    #[must_use]
    pub fn unnamed() -> Self {
        Self {
            connect_devices: false,
            ..Self::default()
        }
    }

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

    /// Whether this computer may use Smart Connect at all.
    #[must_use]
    pub fn has_smart_connect(&self) -> bool {
        self.smart_connect == Some(true)
    }

    /// Whether the network settings let other devices in only on a way the user named. Smart Connect
    /// must not open another one then.
    #[must_use]
    pub fn names_the_way(&self) -> bool {
        self.bind_mode != RemoteBindMode::Lan || self.normalized_public_url().is_some()
    }

    /// The relay, when this computer can be reached with Smart Connect.
    #[must_use]
    pub fn smart_relay(&self) -> Option<&str> {
        let own = self.smart_connect_relay.trim();
        (self.has_smart_connect() && !self.names_the_way()).then_some(if own.is_empty() {
            SMART_RELAY
        } else {
            own
        })
    }

    /// Returns `true` if `path` is currently pinned for always-available remote access.
    ///
    /// Compares against the stored entries, which [`Self::add_pinned_project`] keeps canonical,
    /// without touching the file system (it runs while rendering). Pass a canonical path, such
    /// as a project root from the project store.
    #[must_use]
    pub fn is_project_pinned(&self, path: &Path) -> bool {
        self.pinned_projects.iter().any(|existing| existing == path)
    }

    /// Pins `path` for always-available remote access. Returns `true` if it was newly added.
    ///
    /// Resolves `path` once (a single file system call for an explicit user action) so the
    /// stored entry is canonical.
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
    ///
    /// Compares stored entries without touching the file system, like
    /// [`Self::is_project_pinned`].
    pub fn remove_pinned_project(&mut self, path: &Path) -> bool {
        let before = self.pinned_projects.len();
        self.pinned_projects.retain(|existing| existing != path);
        self.pinned_projects.len() != before
    }

    /// Clamps invalid port numbers, normalizes `public_url`, and deduplicates `pinned_projects`.
    ///
    /// Runs on every config load and save, so it compares the stored paths as written and never
    /// touches the file system; entries are already canonical when pinned.
    pub fn sanitize(&mut self) {
        if self.port < MIN_REMOTE_PORT {
            self.port = DEFAULT_REMOTE_PORT;
        }
        self.public_url = self.public_url.trim().to_owned();
        self.smart_connect_relay = self.smart_connect_relay.trim().to_owned();

        let mut seen = HashSet::new();
        let mut deduped = Vec::with_capacity(self.pinned_projects.len());
        for raw in std::mem::take(&mut self.pinned_projects) {
            if raw.as_os_str().is_empty() {
                continue;
            }
            if seen.insert(raw.clone()) {
                deduped.push(raw);
            }
        }
        self.pinned_projects = deduped;
    }
}

#[cfg(test)]
mod tests;
