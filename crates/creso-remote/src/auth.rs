//! Cryptographic device pairing, SHA-256 token verification, persistent device registry, and
//! sliding-window rate limiting.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tracing::warn;

use crate::RemoteError;

/// Default filename inside CresoEdit's config directory for paired remote devices.
const DEVICES_FILE_NAME: &str = "remote-devices.json";

/// Schema version for `remote-devices.json`.
const DEVICE_STORE_SCHEMA_VERSION: u32 = 1;

/// Lifetime of a generated one-time pairing code.
pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(120);

/// Maximum pairing attempts allowed per IP inside [`RATE_LIMIT_WINDOW`].
const RATE_LIMIT_MAX_ATTEMPTS: usize = 8;

/// Sliding window for pairing rate limiting.
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);

/// Unambiguous Base32-like alphabet (no `0/O/1/I`) for manual entry and QR codes.
const PAIRING_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Metadata for a paired remote device stored on disk (never stores the plaintext token).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDevice {
    /// Stable device identifier.
    pub id: String,
    /// Human-readable device name (e.g. `"Android Chrome"` or `"Pixel 9"`).
    pub label: String,
    /// Hex-encoded SHA-256 hash of the 256-bit bearer/cookie token.
    pub token_hash: String,
    /// Creation timestamp (UNIX seconds).
    pub created_at_secs: u64,
    /// Most recent authenticated request timestamp (UNIX seconds).
    pub last_seen_at_secs: u64,
}

/// Public device metadata safe to display in CresoEdit Settings (omits token hash).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedDeviceInfo {
    /// Stable device identifier.
    pub id: String,
    /// Human-readable device name.
    pub label: String,
    /// Creation timestamp (UNIX seconds).
    pub created_at_secs: u64,
    /// Last authenticated activity timestamp (UNIX seconds).
    pub last_seen_at_secs: u64,
}

impl From<&PairedDevice> for PairedDeviceInfo {
    fn from(device: &PairedDevice) -> Self {
        Self {
            id: device.id.clone(),
            label: device.label.clone(),
            created_at_secs: device.created_at_secs,
            last_seen_at_secs: device.last_seen_at_secs,
        }
    }
}

/// Persisted registry of paired devices (`remote-devices.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PersistedDeviceStore {
    schema_version: u32,
    devices: Vec<PairedDevice>,
}

impl Default for PersistedDeviceStore {
    fn default() -> Self {
        Self {
            schema_version: DEVICE_STORE_SCHEMA_VERSION,
            devices: Vec::new(),
        }
    }
}

/// Active short-lived one-time pairing challenge.
#[derive(Debug, Clone)]
pub struct ActivePairing {
    /// Formatted pairing code (e.g. `"ABCD-EFGH-JKLM"`).
    pub code: String,
    /// Monotonic expiration instant.
    pub expires_at: Instant,
}

impl ActivePairing {
    /// Remaining whole seconds until expiration (`0` if expired).
    #[must_use]
    pub fn remaining_secs(&self) -> u64 {
        self.expires_at
            .saturating_duration_since(Instant::now())
            .as_secs()
    }

    /// Returns `true` when the pairing challenge has expired.
    #[must_use]
    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

/// Failure reason when redeeming a pairing code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairFailure {
    /// Too many attempts from this IP address.
    RateLimited,
    /// No active pairing code, expired code, or mismatch.
    InvalidOrExpired,
}

/// Authenticated device identity returned after token verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedDevice {
    /// Stable device identifier.
    pub id: String,
    /// Device label.
    pub label: String,
}

/// Core authentication manager (guarded by a `RwLock` inside [`crate::RemoteBridge`]).
#[derive(Debug)]
pub struct AuthManager {
    store_path: PathBuf,
    devices: Vec<PairedDevice>,
    active_pairing: Option<ActivePairing>,
    rate_limit: HashMap<IpAddr, VecDeque<Instant>>,
}

impl AuthManager {
    /// Returns the default path for `remote-devices.json` in CresoEdit's config directory.
    #[must_use]
    pub fn default_store_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(DEVICES_FILE_NAME)
    }

    /// Loads paired devices from `store_path`, falling back to an empty registry if missing.
    #[must_use]
    pub fn load_or_empty(store_path: PathBuf) -> Self {
        let devices = fs::read_to_string(&store_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<PersistedDeviceStore>(&raw).ok())
            .filter(|store| store.schema_version == DEVICE_STORE_SCHEMA_VERSION)
            .map_or_default(|store| store.devices);

        Self {
            store_path,
            devices,
            active_pairing: None,
            rate_limit: HashMap::new(),
        }
    }

    /// Lists all paired devices safe for UI display.
    #[must_use]
    pub fn list_devices(&self) -> Vec<PairedDeviceInfo> {
        self.devices.iter().map(PairedDeviceInfo::from).collect()
    }

    /// Returns the currently active pairing challenge if present and not expired.
    #[must_use]
    pub fn active_pairing(&self) -> Option<&ActivePairing> {
        self.active_pairing
            .as_ref()
            .filter(|pairing| !pairing.is_expired())
    }

    /// Generates a new short-lived one-time pairing code, replacing any previous challenge.
    ///
    /// # Errors
    ///
    /// Returns [`RemoteError::Random`] if the OS CSPRNG fails.
    pub fn start_pairing(&mut self) -> Result<ActivePairing, RemoteError> {
        let code = generate_pairing_code()?;
        let pairing = ActivePairing {
            code,
            expires_at: Instant::now() + PAIRING_CODE_TTL,
        };
        self.active_pairing = Some(pairing.clone());
        Ok(pairing)
    }

    /// Cancels any active pairing challenge.
    pub fn cancel_pairing(&mut self) {
        self.active_pairing = None;
    }

    /// Redeems a one-time pairing code for a newly issued 256-bit device token.
    ///
    /// Returns `(device_info, raw_token)` on success.
    ///
    /// # Errors
    ///
    /// Returns [`PairFailure::RateLimited`] or [`PairFailure::InvalidOrExpired`].
    pub fn redeem_pairing(
        &mut self,
        client_ip: IpAddr,
        submitted_code: &str,
        device_label: Option<&str>,
    ) -> Result<(PairedDeviceInfo, String), PairFailure> {
        if !self.check_rate_limit(client_ip) {
            return Err(PairFailure::RateLimited);
        }

        let Some(active) = self.active_pairing.as_ref() else {
            return Err(PairFailure::InvalidOrExpired);
        };
        if active.is_expired() {
            self.active_pairing = None;
            return Err(PairFailure::InvalidOrExpired);
        }

        let expected_norm = normalize_pairing_code(&active.code);
        let submitted_norm = normalize_pairing_code(submitted_code);
        let expected_hash = sha256_bytes(expected_norm.as_bytes());
        let submitted_hash = sha256_bytes(submitted_norm.as_bytes());
        if !bool::from(expected_hash.ct_eq(&submitted_hash)) {
            return Err(PairFailure::InvalidOrExpired);
        }

        // Single-use: consume the challenge immediately before issuing credentials.
        self.active_pairing = None;

        let Ok(raw_token) = generate_hex_secret(32) else {
            return Err(PairFailure::InvalidOrExpired);
        };
        let Ok(device_id) = generate_hex_secret(8) else {
            return Err(PairFailure::InvalidOrExpired);
        };

        let now = now_unix_secs();
        let label = sanitize_device_label(device_label);
        let device = PairedDevice {
            id: device_id,
            label,
            token_hash: hex::encode(sha256_bytes(raw_token.as_bytes())),
            created_at_secs: now,
            last_seen_at_secs: now,
        };
        let info = PairedDeviceInfo::from(&device);
        self.devices.push(device);
        if let Err(err) = self.save() {
            warn!(?err, "Failed to persist paired remote devices");
        }
        Ok((info, raw_token))
    }

    /// Verifies a raw bearer/cookie token in constant time and updates `last_seen_at_secs`.
    pub fn verify_token(&mut self, raw_token: &str) -> Option<AuthenticatedDevice> {
        if raw_token.len() < 32 {
            return None;
        }
        let candidate_digest = sha256_bytes(raw_token.as_bytes());
        let mut matched_idx = None;
        for (idx, device) in self.devices.iter().enumerate() {
            if let Ok(stored_bytes) = hex::decode(&device.token_hash)
                && stored_bytes.len() == 32
                && bool::from(stored_bytes.as_slice().ct_eq(&candidate_digest))
            {
                matched_idx = Some(idx);
            }
        }

        let idx = matched_idx?;
        let device = self.devices.get_mut(idx)?;
        let now = now_unix_secs();
        // Throttle disk writes for last_seen updates to once per minute.
        let should_persist = now.saturating_sub(device.last_seen_at_secs) >= 60;
        device.last_seen_at_secs = now;
        let auth = AuthenticatedDevice {
            id: device.id.clone(),
            label: device.label.clone(),
        };
        if should_persist && let Err(err) = self.save() {
            warn!(?err, "Failed to persist device last_seen timestamp");
        }
        Some(auth)
    }

    /// Returns `true` while the device with this ID is still paired.
    #[must_use]
    pub fn has_device(&self, device_id: &str) -> bool {
        self.devices.iter().any(|d| d.id == device_id)
    }

    /// Revokes a single paired device by ID. Returns `true` if a device was removed.
    pub fn revoke_device(&mut self, device_id: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|d| d.id != device_id);
        let removed = self.devices.len() != before;
        if removed && let Err(err) = self.save() {
            warn!(?err, "Failed to persist paired remote devices after revoke");
        }
        removed
    }

    /// Revokes all paired devices and cancels any active pairing challenge. Returns `true` if a
    /// device was removed.
    pub fn revoke_all(&mut self) -> bool {
        self.active_pairing = None;
        if self.devices.is_empty() {
            return false;
        }
        self.devices.clear();
        if let Err(err) = self.save() {
            warn!(
                ?err,
                "Failed to persist paired remote devices after revoke_all"
            );
        }
        true
    }

    fn check_rate_limit(&mut self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let entries = self.rate_limit.entry(ip).or_default();
        while let Some(&front) = entries.front() {
            if now.saturating_duration_since(front) > RATE_LIMIT_WINDOW {
                entries.pop_front();
            } else {
                break;
            }
        }
        if entries.len() >= RATE_LIMIT_MAX_ATTEMPTS {
            return false;
        }
        entries.push_back(now);
        true
    }

    fn save(&self) -> Result<(), RemoteError> {
        let store = PersistedDeviceStore {
            schema_version: DEVICE_STORE_SCHEMA_VERSION,
            devices: self.devices.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&store)?;
        creso_core::atomic_write(&self.store_path, &bytes).map_err(|err| {
            RemoteError::Io(std::io::Error::other(format!(
                "atomic_write {}: {err}",
                self.store_path.display()
            )))
        })?;
        restrict_file_permissions(&self.store_path);
        Ok(())
    }
}

#[cfg(unix)]
fn restrict_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(err) = fs::set_permissions(path, fs::Permissions::from_mode(0o600)) {
        warn!(?err, path = %path.display(), "Failed to set 0600 permissions on remote-devices.json");
    }
}

#[cfg(not(unix))]
fn restrict_file_permissions(_path: &Path) {}

fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(input);
    hasher.finalize().into()
}

fn generate_hex_secret(num_bytes: usize) -> Result<String, RemoteError> {
    let mut buf = vec![0_u8; num_bytes];
    getrandom::fill(&mut buf).map_err(|err| RemoteError::Random(err.to_string()))?;
    Ok(hex::encode(buf))
}

fn generate_pairing_code() -> Result<String, RemoteError> {
    let mut raw = [0_u8; 12];
    getrandom::fill(&mut raw).map_err(|err| RemoteError::Random(err.to_string()))?;
    let mut code = String::with_capacity(14);
    for (idx, byte) in raw.into_iter().enumerate() {
        if idx == 4 || idx == 8 {
            code.push('-');
        }
        let alphabet_idx = usize::from(byte) % PAIRING_ALPHABET.len();
        if let Some(&ch) = PAIRING_ALPHABET.get(alphabet_idx) {
            code.push(char::from(ch));
        }
    }
    Ok(code)
}

fn normalize_pairing_code(raw: &str) -> String {
    raw.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

fn sanitize_device_label(raw: Option<&str>) -> String {
    let cleaned = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(48).collect::<String>());
    cleaned.unwrap_or_else(|| String::from("Mobile Browser"))
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::{AuthManager, PairFailure};

    #[test]
    fn pairing_issues_verifiable_token_and_persists_hash_only()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("remote-devices.json");
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);

        let mut mgr = AuthManager::load_or_empty(path.clone());
        let challenge = mgr.start_pairing()?;
        assert_eq!(challenge.code.len(), 14);

        // Wrong code fails.
        assert_eq!(
            mgr.redeem_pairing(ip, "WRONG-CODE-0000", Some("Phone")),
            Err(PairFailure::InvalidOrExpired)
        );

        // Correct code succeeds even without dashes and lowercase.
        let compact = challenge.code.replace('-', "").to_lowercase();
        let (device, token) = mgr
            .redeem_pairing(ip, &compact, Some("Pixel 9"))
            .map_err(|err| format!("pair failed: {err:?}"))?;
        assert_eq!(device.label, "Pixel 9");
        assert_eq!(token.len(), 64);

        // Single-use: second redeem must fail.
        assert_eq!(
            mgr.redeem_pairing(ip, &challenge.code, Some("Replay")),
            Err(PairFailure::InvalidOrExpired)
        );

        // Raw token must never appear on disk.
        let disk = std::fs::read_to_string(&path)?;
        assert!(!disk.contains(&token));

        // Reloading from disk still authenticates the token.
        let mut reloaded = AuthManager::load_or_empty(path);
        let auth = reloaded
            .verify_token(&token)
            .ok_or("reloaded token should verify")?;
        assert_eq!(auth.id, device.id);
        assert_eq!(auth.label, "Pixel 9");

        // Revocation invalidates the token.
        assert!(reloaded.has_device(&device.id));
        assert!(reloaded.revoke_device(&device.id));
        assert!(!reloaded.has_device(&device.id));
        assert!(reloaded.verify_token(&token).is_none());
        Ok(())
    }

    #[test]
    fn pairing_rate_limits_repeated_attempts() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("remote-devices.json");
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));

        let mut mgr = AuthManager::load_or_empty(path);
        let _ = mgr.start_pairing()?;
        for _ in 0..8 {
            assert_eq!(
                mgr.redeem_pairing(ip, "AAAA-BBBB-CCCC", None),
                Err(PairFailure::InvalidOrExpired)
            );
        }
        assert_eq!(
            mgr.redeem_pairing(ip, "AAAA-BBBB-CCCC", None),
            Err(PairFailure::RateLimited)
        );
        Ok(())
    }
}
