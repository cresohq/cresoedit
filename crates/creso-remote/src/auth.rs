//! Cryptographic device pairing, SHA-256 token verification, persistent device registry, and
//! sliding-window rate limiting.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use creso_core::clock::unix_secs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tracing::warn;

use crate::RemoteError;
use crate::push::PushTarget;

mod introductions;
mod push;

use introductions::Ticket;
pub use introductions::{
    ClientIdentity, ConnectError, DeviceKind, Introducer, NewTicket, Newcomer, computer_id,
    is_scan_newer,
};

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
    /// Hex-encoded SHA-256 hash of the 256-bit bearer token.
    pub token_hash: String,
    /// Creation timestamp (UNIX seconds).
    pub created_at_secs: u64,
    /// Most recent authenticated request timestamp (UNIX seconds).
    pub last_seen_at_secs: u64,
    /// Where its notifications go, while it wants any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) push: Option<PushTarget>,
    /// Who it is, also when it pairs again. Older apps do not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client: Option<ClientIdentity>,
    /// Whether it may bring other devices along.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    introduces: bool,
    /// The label of the device that brought it along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    via: Option<String>,
    /// It did not use its token yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_new: bool,
    /// What it proves with each connection of Smart Connect, when it was paired through one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) identity: Option<String>,
}

/// Public device metadata safe to display in CresoEdit Settings (omits token hash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDeviceInfo {
    /// Stable device identifier.
    pub id: String,
    /// Human-readable device name.
    pub label: String,
    /// Creation timestamp (UNIX seconds).
    pub created_at_secs: u64,
    /// Last authenticated activity timestamp (UNIX seconds).
    pub last_seen_at_secs: u64,
    /// The label of the device that brought it along, when the user did not pair it by code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// Whether it was paired through Smart Connect, and so also connects from other networks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_smart: bool,
}

impl From<&PairedDevice> for PairedDeviceInfo {
    fn from(device: &PairedDevice) -> Self {
        Self {
            id: device.id.clone(),
            label: device.label.clone(),
            created_at_secs: device.created_at_secs,
            last_seen_at_secs: device.last_seen_at_secs,
            via: device.via.clone(),
            is_smart: device.identity.is_some(),
        }
    }
}

/// Persisted registry of paired devices (`remote-devices.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PersistedDeviceStore {
    schema_version: u32,
    devices: Vec<PairedDevice>,
    /// The client IDs of devices the user removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blocked: Vec<String>,
    /// When they were removed, in Unix time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    blocked_at: BTreeMap<String, u64>,
    /// The hashes of the last tokens the user ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ended: Vec<String>,
    /// Introductions that were not used yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tickets: Vec<Ticket>,
}

impl Default for PersistedDeviceStore {
    fn default() -> Self {
        Self {
            schema_version: DEVICE_STORE_SCHEMA_VERSION,
            devices: Vec::new(),
            blocked: Vec::new(),
            blocked_at: BTreeMap::new(),
            ended: Vec::new(),
            tickets: Vec::new(),
        }
    }
}

/// The paired devices in `store_path`. A file that cannot be understood is kept beside it, because
/// the next pairing writes a new one.
fn read_devices(store_path: &Path) -> PersistedDeviceStore {
    let raw = match fs::read_to_string(store_path) {
        Ok(raw) => raw,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                warn!(%err, "Could not read the paired remote devices; they must pair again");
            }
            return PersistedDeviceStore::default();
        }
    };
    parse_devices(&raw).unwrap_or_else(|| {
        let copy = store_path.with_extension("unreadable.json");
        let kept = fs::copy(store_path, &copy);
        warn!(copy = %copy.display(), ?kept, "Paired remote devices unreadable; they must pair again");
        PersistedDeviceStore::default()
    })
}

fn parse_devices(raw: &str) -> Option<PersistedDeviceStore> {
    serde_json::from_str::<PersistedDeviceStore>(raw)
        .inspect_err(|err| warn!(%err, "The list of paired remote devices is damaged"))
        .ok()
        .filter(|store| store.schema_version == DEVICE_STORE_SCHEMA_VERSION)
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
    /// The ID of this computer.
    computer_id: Option<String>,
    /// Whether the user wants automatic connections.
    connects: bool,
    /// The client IDs of devices the user removed: only pairing or a newer scan brings them back.
    blocked: Vec<String>,
    blocked_at: BTreeMap<String, u64>,
    ended: Vec<String>,
    tickets: Vec<Ticket>,
    /// A device that paired again took the place of its older self.
    replaced: bool,
}

impl AuthManager {
    /// Returns the default path for `remote-devices.json` in CresoEdit's state directory.
    #[must_use]
    pub fn default_store_path() -> PathBuf {
        creso_core::paths::remote_devices_path()
    }

    /// Loads paired devices from `store_path`, falling back to an empty registry if missing.
    #[must_use]
    pub fn load_or_empty(store_path: PathBuf) -> Self {
        let stored = read_devices(&store_path);
        let computer_id = store_path.parent().and_then(computer_id);
        Self {
            store_path,
            devices: stored.devices,
            active_pairing: None,
            rate_limit: HashMap::new(),
            computer_id,
            connects: false,
            blocked: stored.blocked,
            blocked_at: stored.blocked_at,
            ended: stored.ended,
            tickets: stored.tickets,
            replaced: false,
        }
    }

    /// Reloads the paired devices from disk, picking up devices another CresoEdit process
    /// paired or revoked meanwhile. Keeps the active pairing challenge, and keeps the devices in
    /// memory when the file exists but cannot be read or understood.
    pub fn reload_devices(&mut self) {
        match fs::read_to_string(&self.store_path) {
            Ok(raw) => {
                if let Some(stored) = parse_devices(&raw) {
                    self.devices = stored.devices;
                    self.blocked = stored.blocked;
                    self.blocked_at = stored.blocked_at;
                    self.ended = stored.ended;
                    self.tickets = stored.tickets;
                } else {
                    warn!("Paired remote devices unreadable; keeping the known devices");
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.devices.clear(),
            Err(err) => warn!(?err, "Could not reload paired remote devices"),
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

    /// Redeems a one-time pairing code, or the ticket of an introduction, for a newly issued
    /// 256-bit device token.
    ///
    /// `identity` is what the device proved about itself, if the connection asked for it. It then
    /// needs both, the token and this identity.
    ///
    /// Returns `(device_info, raw_token)` on success.
    ///
    /// # Errors
    ///
    /// Returns [`PairFailure::RateLimited`] or [`PairFailure::InvalidOrExpired`].
    pub fn redeem_pairing<'a>(
        &mut self,
        client_ip: IpAddr,
        submitted_code: &str,
        newcomer: impl Into<Newcomer<'a>>,
        identity: Option<&str>,
    ) -> Result<(PairedDeviceInfo, String), PairFailure> {
        // Through an invitation as well as with a code, the user decided about this device.
        let newcomer = newcomer.into();
        // Nobody guesses a ticket, so it does not count as an attempt, and the code stays.
        if Self::is_ticket(submitted_code) {
            let ticket = self.take_ticket(submitted_code, &newcomer);
            let ticket = ticket.ok_or(PairFailure::InvalidOrExpired)?;
            return self.issue_token(newcomer, Some(&ticket), identity);
        }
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
        self.issue_token(newcomer, None, identity)
    }

    fn issue_token(
        &mut self,
        newcomer: Newcomer<'_>,
        ticket: Option<&Ticket>,
        identity: Option<&str>,
    ) -> Result<(PairedDeviceInfo, String), PairFailure> {
        let no_secret = |err: RemoteError| {
            warn!(%err, "Could not create the credentials of a paired device");
            PairFailure::InvalidOrExpired
        };
        let raw_token = generate_hex_secret(32).map_err(no_secret)?;
        let device_id = generate_hex_secret(8).map_err(no_secret)?;

        let now = unix_secs();
        let label = sanitize_device_label(newcomer.label);
        let mut device = PairedDevice {
            id: device_id,
            label,
            token_hash: hex::encode(sha256_bytes(raw_token.as_bytes())),
            created_at_secs: now,
            last_seen_at_secs: now,
            push: None,
            client: newcomer.identity,
            introduces: false,
            via: None,
            is_new: true,
            identity: identity.map(str::to_owned),
        };
        self.admit(&mut device, ticket);
        let info = PairedDeviceInfo::from(&device);
        self.devices.push(device);
        self.save_or_warn();
        Ok((info, raw_token))
    }

    /// The place of the device with this raw bearer token. Compares in constant time.
    fn position_of_token(&self, raw_token: &str) -> Option<usize> {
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

        matched_idx
    }

    /// Verifies a raw bearer token in constant time and updates `last_seen_at_secs`.
    pub fn verify_token(&mut self, raw_token: &str) -> Option<AuthenticatedDevice> {
        let idx = self.position_of_token(raw_token)?;
        let device = self.devices.get_mut(idx)?;
        let now = unix_secs();
        // Throttle disk writes for last_seen updates to once per minute.
        let is_due = now.saturating_sub(device.last_seen_at_secs) >= 60;
        device.last_seen_at_secs = now;
        let auth = AuthenticatedDevice {
            id: device.id.clone(),
            label: device.label.clone(),
        };
        let is_first = self.confirm(idx);
        if (is_due || is_first)
            && let Err(err) = self.save()
        {
            warn!(?err, "Failed to persist device last_seen timestamp");
        }
        Some(auth)
    }

    /// Returns `true` while the device with this ID is still paired.
    #[must_use]
    pub fn has_device(&self, device_id: &str) -> bool {
        self.devices.iter().any(|d| d.id == device_id)
    }

    /// Where the list is.
    #[cfg(feature = "smart-connect")]
    pub(crate) fn store_path(&self) -> &Path {
        &self.store_path
    }

    #[cfg(feature = "smart-connect")]
    pub(crate) fn knows_identity(&self, identity: &str) -> bool {
        let mut known = self.devices.iter().map(|device| device.identity.as_deref());
        known.any(|known| known == Some(identity))
    }

    /// The identity that has to come with this raw bearer token. Looking is no use of the token: the
    /// first one ends the access the device had before.
    #[cfg(feature = "smart-connect")]
    pub(crate) fn identity_for(&self, raw_token: &str) -> Option<&str> {
        let device = self.devices.get(self.position_of_token(raw_token)?)?;
        device.identity.as_deref()
    }

    /// Revokes a single paired device by ID. No other device can bring it back. Returns `true` if a device was removed.
    ///
    /// # Errors
    /// The device has no access any more, but the list could not be saved.
    pub fn revoke_device(&mut self, device_id: &str) -> Result<bool, RemoteError> {
        self.remove_device(device_id, true)
    }

    /// The device with this token leaves by itself, so it may come back. What the same client had
    /// before stays when it never used this token. Returns `true` if a device was removed.
    ///
    /// # Errors
    /// The device has no access any more, but the list could not be saved.
    pub fn sign_out(&mut self, raw_token: &str) -> Result<bool, RemoteError> {
        let device = self.position_of_token(raw_token);
        let device = device.and_then(|index| self.devices.get(index));
        let Some(id) = device.map(|device| device.id.clone()) else {
            return Ok(false);
        };
        self.remove_device(&id, false)
    }

    fn remove_device(&mut self, device_id: &str, blocks: bool) -> Result<bool, RemoteError> {
        let Some(index) = self.devices.iter().position(|d| d.id == device_id) else {
            return Ok(false);
        };
        let device = self.devices.remove(index);
        if blocks {
            // Its older self, if it did not use the new token yet, goes with it.
            self.devices
                .retain(|other| device.client.is_none() || other.client != device.client);
            self.block(&device);
        } else if !self.devices.iter().any(|d| d.client == device.client) {
            self.forget_tickets_of(&device);
        }
        self.save().inspect_err(|err| {
            warn!(?err, "Failed to persist paired remote devices after revoke");
        })?;
        Ok(true)
    }

    /// Revokes all paired devices and cancels any active pairing challenge. Returns `true` if a
    /// device was removed.
    ///
    /// # Errors
    /// No device has access any more, but the list could not be saved.
    pub fn revoke_all(&mut self) -> Result<bool, RemoteError> {
        self.active_pairing = None;
        if self.devices.is_empty() {
            return Ok(false);
        }
        for device in std::mem::take(&mut self.devices) {
            self.block(&device);
        }
        self.tickets.clear();
        self.save().inspect_err(|err| {
            warn!(
                ?err,
                "Failed to persist paired remote devices after revoke_all"
            );
        })?;
        Ok(true)
    }

    fn check_rate_limit(&mut self, ip: IpAddr) -> bool {
        self.check_rate_limit_at(ip, Instant::now())
    }

    fn check_rate_limit_at(&mut self, ip: IpAddr, now: Instant) -> bool {
        // Forget addresses whose newest attempt left the window, so clients that rotate
        // (IPv6) source addresses cannot grow the table for as long as the app runs.
        self.rate_limit.retain(|_, hits| {
            hits.back()
                .is_some_and(|last| now.saturating_duration_since(*last) <= RATE_LIMIT_WINDOW)
        });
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

    fn save_or_warn(&self) {
        if let Err(err) = self.save() {
            warn!(?err, "Failed to persist paired remote devices");
        }
    }

    fn save(&self) -> Result<(), RemoteError> {
        let store = PersistedDeviceStore {
            schema_version: DEVICE_STORE_SCHEMA_VERSION,
            devices: self.devices.clone(),
            blocked: self.blocked.clone(),
            blocked_at: self.blocked_at.clone(),
            ended: self.ended.clone(),
            tickets: self.tickets.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&store)?;
        if let Some(parent) = self.store_path.parent() {
            fs::create_dir_all(parent)?;
        }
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
const fn restrict_file_permissions(_path: &Path) {}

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
    cleaned.unwrap_or_else(|| String::from("Phone"))
}

#[cfg(test)]
mod tests;
