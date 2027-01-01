//! Devices that bring other devices along: a phone introduces two computers to each other, and a
//! computer introduces a new phone to the computers it knows.
//!
//! An introduction is a one-time ticket for one client, which gets a token of its own for it. Only
//! a device that was paired while the user allowed this may ask for one, and an introduced phone
//! never may: a phone that reaches two groups of computers does not join them.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use creso_core::clock::unix_secs;
use serde::{Deserialize, Serialize};
use tracing::warn;

use super::{AuthManager, PairedDevice, generate_hex_secret, sanitize_device_label, sha256_bytes};
use crate::RemoteError;

/// The bytes of a ticket, which as text is far longer than a code somebody types.
const TICKET_BYTES: usize = 32;
/// A computer may be off for days before it can use its ticket.
const COMPUTER_TICKET_SECS: u64 = 7 * 24 * 60 * 60;
/// A phone uses its ticket at once.
const PHONE_TICKET_SECS: u64 = 10 * 60;
/// More open tickets than anybody has devices.
const MOST_TICKETS: usize = 64;
/// A phone that tries again gets another ticket, while an earlier one may be waiting to be used.
const MOST_TICKETS_OF_ONE: usize = 8;
/// A scan this close to a removal was not made because of it: both are only known to the second, and
/// the message about the scan took a while.
const SAME_MOMENT_SECS: u64 = 2;
/// The clients that were revoked last are remembered.
const MOST_BLOCKED: usize = 256;
/// More machines than share one folder. Containers may be a new one at every start.
const MOST_MACHINES: usize = 16;
const ID_FILE: &str = "computer-id";

/// What a paired device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// The phone app, also on a tablet.
    Phone,
    /// Another computer that runs `CresoEdit`.
    Computer,
}

/// Names a program on one device for good, also when it pairs again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientIdentity {
    /// Random and not secret.
    pub id: String,
    /// What it is.
    pub kind: DeviceKind,
}

impl ClientIdentity {
    /// `None` when `id` is missing or cannot be one: older apps have none.
    #[must_use]
    pub fn new(id: Option<&str>, kind: Option<DeviceKind>) -> Option<Self> {
        let id = id.filter(|id| is_id(id))?.to_owned();
        kind.map(|kind| Self { id, kind })
    }
}

fn is_id(id: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    (16..=64).contains(&id.len()) && id.bytes().all(allowed)
}

/// Who wants to pair.
#[derive(Debug, Clone, Default)]
pub struct Newcomer<'a> {
    /// What the device calls itself.
    pub label: Option<&'a str>,
    /// `None` for older apps.
    pub identity: Option<ClientIdentity>,
}

impl<'a> From<Option<&'a str>> for Newcomer<'a> {
    fn from(label: Option<&'a str>) -> Self {
        Self {
            label,
            identity: None,
        }
    }
}

/// Why a device is not connected with another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    /// The user of this computer does not want it.
    #[error("Automatic connections are off on this computer.")]
    Off,
    /// The device was paired without this right.
    #[error("This device may not add other devices.")]
    NotAllowed,
    /// The user removed the other device here. Only pairing or a newer scan brings it back.
    #[error("The device was removed on this computer. Pair it again.")]
    Removed,
    /// The other computer refuses, or the ticket is used up.
    #[error("The other computer refused the connection.")]
    Refused,
    /// The other computer does not answer now.
    #[error("The other computer does not answer.")]
    NotReachable,
    /// Nothing is known about the other computer.
    #[error("This computer does not know the other one.")]
    Unknown,
    /// Something here went wrong, which was logged.
    #[error("The connection could not be saved.")]
    NotSaved,
}

impl ConnectError {
    /// The reason for programs.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::NotAllowed => "not_allowed",
            Self::Removed => "removed",
            Self::Refused => "refused",
            Self::NotReachable => "not_reachable",
            Self::Unknown => "unknown",
            Self::NotSaved => "not_saved",
        }
    }
}

/// Whether the user paired a device on purpose after something was removed. Both are Unix times.
#[must_use]
pub const fn is_scan_newer(scanned_at: u64, removed_at: u64) -> bool {
    scanned_at > removed_at.saturating_add(SAME_MOMENT_SECS)
}

/// A device that may bring others along.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Introducer {
    /// Who it is.
    pub client: ClientIdentity,
    /// When the user paired it here, in Unix time.
    pub paired_at_secs: u64,
}

/// A ticket that was just made.
#[derive(Clone, PartialEq, Eq)]
pub struct NewTicket {
    /// Takes the place of a code.
    pub secret: String,
    /// How long it is good.
    pub lasts: Duration,
}

impl std::fmt::Debug for NewTicket {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("NewTicket(…)")
    }
}

/// An open introduction. The ticket itself is never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Ticket {
    hash: String,
    /// Who may use it.
    client: ClientIdentity,
    /// The client that asked for it, and its label. It may pair again meanwhile.
    issuer: String,
    via: String,
    expires_at_secs: u64,
}

/// The ID of this computer, which is made the first time. It lies next to the paired devices.
/// Blocks. `None` when it can be neither read nor written: then nothing is connected by itself.
#[must_use]
pub fn computer_id(folder: &Path) -> Option<String> {
    static MACHINE: OnceLock<Option<String>> = OnceLock::new();
    let machine = MACHINE.get_or_init(creso_core::machine::machine_id);
    id_on(machine.as_deref(), folder)
}

/// The ID in `folder` on this `machine`. The file has a line for each machine that used the folder:
/// a new computer that got a copy has an ID of its own, and so has each of several that share it.
fn id_on(machine: Option<&str>, folder: &Path) -> Option<String> {
    let path = folder.join(ID_FILE);
    let made = creso_core::with_settings_lock(&path, || {
        let text = creso_core::private_file::read(&path)?.unwrap_or_default();
        let mut lines = text.lines().filter_map(IdLine::read).collect::<Vec<_>>();
        let Some(machine) = machine else {
            // The system does not say which machine this is, perhaps only this time.
            match lines.as_slice() {
                [] => {}
                [line] => return Ok(Some(line.id.clone())),
                _ => return Ok(None),
            }
            let id = generate_hex_secret(16)?;
            write_ids(&path, &[IdLine::new(id.clone(), None)])?;
            return Ok(Some(id));
        };
        if let Some(line) = lines.iter().find(|line| line.is_of(machine)) {
            return Ok(Some(line.id.clone()));
        }
        let unmarked = lines.iter().position(|line| line.mark.is_none());
        let id = match unmarked {
            Some(at) => lines.remove(at).id,
            None => generate_hex_secret(16)?,
        };
        lines.push(IdLine::new(id.clone(), Some(machine)));
        let oldest = lines.len().saturating_sub(MOST_MACHINES);
        write_ids(&path, lines.get(oldest..).unwrap_or(&lines))?;
        Ok::<_, RemoteError>(Some(id))
    });
    made.inspect_err(|err| warn!(%err, "This computer has no ID for automatic connections"))
        .ok()
        .flatten()
}

/// An ID and the machine it is for. The machine is not named, only marked.
struct IdLine {
    id: String,
    mark: Option<String>,
}

impl IdLine {
    fn new(id: String, machine: Option<&str>) -> Self {
        let mark = machine.map(|machine| Self::mark(&id, machine));
        Self { id, mark }
    }

    fn mark(id: &str, machine: &str) -> String {
        hex::encode(sha256_bytes(format!("{id} {machine}").as_bytes()))
    }

    fn read(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let id = words.next().filter(|id| is_id(id))?.to_owned();
        let mark = words.next().map(str::to_owned);
        Some(Self { id, mark })
    }

    fn is_of(&self, machine: &str) -> bool {
        self.mark.as_ref() == Some(&Self::mark(&self.id, machine))
    }
}

fn write_ids(path: &Path, lines: &[IdLine]) -> Result<(), RemoteError> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let line = |line: &IdLine| format!("{} {}\n", line.id, line.mark.as_deref().unwrap_or(""));
    let text: String = lines.iter().map(line).collect();
    Ok(creso_core::sharing::replace(path, text.as_bytes())?)
}

impl AuthManager {
    /// The ID of this computer.
    #[must_use]
    pub fn computer_id(&self) -> Option<&str> {
        self.computer_id.as_deref()
    }

    /// Whether devices paired from now on may bring others along. Turning it off ends the
    /// introductions that are open.
    pub fn set_connects(&mut self, connects: bool) {
        self.connects = connects && self.computer_id.is_some();
        if !connects && !self.tickets.is_empty() {
            self.tickets.clear();
            self.save_or_warn();
        }
    }

    /// Whether introductions are open, also some that ran out.
    pub(crate) const fn has_tickets(&self) -> bool {
        !self.tickets.is_empty()
    }

    /// Whether a device may come with a ticket now.
    #[cfg(feature = "smart-connect")]
    pub(crate) fn expects_guests(&self) -> bool {
        let now = unix_secs();
        let mut tickets = self.tickets.iter();
        self.connects && tickets.any(|ticket| ticket.expires_at_secs > now)
    }

    /// Whether the user wants automatic connections.
    #[must_use]
    pub const fn connects(&self) -> bool {
        self.connects
    }

    /// The device `device_id`, if it may bring others along now.
    ///
    /// # Errors
    /// Says why it may not.
    pub fn introducer(&self, device_id: &str) -> Result<Introducer, ConnectError> {
        if !self.connects {
            return Err(ConnectError::Off);
        }
        let device = self.devices.iter().find(|device| device.id == device_id);
        device
            .filter(|device| device.introduces)
            .and_then(|device| {
                Some(Introducer {
                    client: device.client.clone()?,
                    paired_at_secs: device.created_at_secs,
                })
            })
            .ok_or(ConnectError::NotAllowed)
    }

    /// The identity the device `device_id` paired with.
    #[must_use]
    pub fn identity(&self, device_id: &str) -> Option<&ClientIdentity> {
        let device = self.devices.iter().find(|device| device.id == device_id)?;
        device.client.as_ref()
    }

    /// Makes a one-time ticket for the client `client_id`: a computer if a phone asks, and a phone
    /// if a computer asks. The user scanned a code for it `scanned_ago` seconds ago: that brings back
    /// a client that was removed before. Older phones do not say it, and count from their own pairing.
    ///
    /// # Errors
    /// Says why there is none.
    pub fn introduce(
        &mut self,
        device_id: &str,
        client_id: &str,
        scanned_ago: Option<u64>,
    ) -> Result<NewTicket, ConnectError> {
        let Introducer {
            client: issuer,
            paired_at_secs,
        } = self.introducer(device_id)?;
        let (kind, lasts) = match issuer.kind {
            DeviceKind::Phone => (DeviceKind::Computer, COMPUTER_TICKET_SECS),
            DeviceKind::Computer => (DeviceKind::Phone, PHONE_TICKET_SECS),
        };
        let client =
            ClientIdentity::new(Some(client_id), Some(kind)).ok_or(ConnectError::NotAllowed)?;
        if self.computer_id() == Some(client_id) {
            return Err(ConnectError::NotAllowed);
        }
        let now = unix_secs();
        let scanned_at = match (scanned_ago, issuer.kind) {
            (Some(ago), _) => now.saturating_sub(ago),
            (None, DeviceKind::Phone) => paired_at_secs,
            (None, DeviceKind::Computer) => 0,
        };
        if let Some(removed_at) = self.blocked_at(&client.id) {
            if !is_scan_newer(scanned_at, removed_at) {
                return Err(ConnectError::Removed);
            }
            self.unblock(&client.id);
        }
        // It needs no help, and its access must not go to a computer that only knows its ID. One
        // that was introduced and never came may have lost the answer.
        let has_access = self.devices.iter().any(|known| {
            known.client.as_ref() == Some(&client) && (known.via.is_none() || !known.is_new)
        });
        if kind == DeviceKind::Phone && has_access {
            return Err(ConnectError::NotAllowed);
        }
        let secret = generate_hex_secret(TICKET_BYTES).map_err(|err| {
            warn!(%err, "Could not create a ticket for another device");
            ConnectError::NotSaved
        })?;
        let before = self.tickets.clone();
        self.tickets.retain(|ticket| ticket.expires_at_secs > now);
        let same = |ticket: &Ticket| ticket.client == client;
        let count = self.tickets.iter().filter(|ticket| same(ticket)).count();
        let oldest = if count >= MOST_TICKETS_OF_ONE {
            self.tickets.iter().position(same)
        } else {
            (self.tickets.len() >= MOST_TICKETS).then_some(0)
        };
        if let Some(oldest) = oldest {
            self.tickets.remove(oldest);
        }
        let device = self.devices.iter().find(|device| device.id == device_id);
        self.tickets.push(Ticket {
            hash: hex::encode(sha256_bytes(secret.as_bytes())),
            client,
            issuer: issuer.id,
            via: device.map_or_else(String::new, |device| device.label.clone()),
            expires_at_secs: now.saturating_add(lasts),
        });
        if let Err(err) = self.save() {
            warn!(%err, "Could not save a ticket for another device");
            self.tickets = before;
            return Err(ConnectError::NotSaved);
        }
        Ok(NewTicket {
            secret,
            lasts: Duration::from_secs(lasts),
        })
    }

    /// Whether `code` is a ticket and no code somebody typed.
    pub(super) const fn is_ticket(code: &str) -> bool {
        code.len() == TICKET_BYTES * 2
    }

    /// Uses up the ticket `code` of `newcomer`.
    pub(super) fn take_ticket(&mut self, code: &str, newcomer: &Newcomer<'_>) -> Option<Ticket> {
        let client = newcomer.identity.as_ref()?;
        let hash = hex::encode(sha256_bytes(code.as_bytes()));
        let now = unix_secs();
        // The hash of a random secret says nothing about it, so comparing may take different times.
        let at = self.tickets.iter().position(|ticket| {
            ticket.hash == hash && ticket.client == *client && ticket.expires_at_secs > now
        })?;
        let ticket = self.tickets.remove(at);
        // The others were made for the same connection.
        self.tickets.retain(|other| other.client != *client);
        self.connects.then_some(ticket)
    }

    /// What a device that pairs may do, and who brought it. By code it is the user who decides,
    /// also about a client that was removed before.
    pub(super) fn admit(&mut self, device: &mut PairedDevice, ticket: Option<&Ticket>) {
        let Some(client) = device.client.clone() else {
            return;
        };
        let Some(ticket) = ticket else {
            self.unblock(&client.id);
            self.tickets.retain(|ticket| ticket.client.id != client.id);
            device.introduces = self.connects;
            return;
        };
        device.introduces = client.kind == DeviceKind::Computer;
        device.via = Some(sanitize_device_label(Some(&ticket.via)));
    }

    /// The device at `index` uses its token for the first time: what the same client had before is
    /// over. Until then the old token works, because the answer with the new one may be lost.
    pub(super) fn confirm(&mut self, index: usize) -> bool {
        let Some(device) = self.devices.get_mut(index) else {
            return false;
        };
        if !std::mem::take(&mut device.is_new) {
            return false;
        }
        let client = device.client.clone();
        // Two computers may have asked for the same phone. Who came first stays.
        let is_guest = device.via.is_some()
            && client
                .as_ref()
                .is_some_and(|client| client.kind == DeviceKind::Phone);
        let before = self.devices.len();
        // Later ones may be on their way to the same client.
        let mut at = 0;
        self.devices.retain(|other| {
            let is_earlier = at < index;
            at += 1;
            let stays = is_guest && !other.is_new;
            !is_earlier || stays || client.is_none() || other.client != client
        });
        self.replaced |= self.devices.len() != before;
        true
    }

    /// Whether a device was replaced since the last call.
    pub(crate) const fn take_replaced(&mut self) -> bool {
        std::mem::replace(&mut self.replaced, false)
    }

    /// Nobody brings the removed `device` back, and it brings nobody along any more.
    pub(super) fn block(&mut self, device: &PairedDevice) {
        self.forget_tickets_of(device);
        self.remember_ended([device.token_hash.clone()]);
        if let Some(client) = &device.client {
            self.block_client(&client.id);
        }
    }

    pub(super) fn block_client(&mut self, client_id: &str) {
        self.unblock(client_id);
        if self.blocked.len() >= MOST_BLOCKED {
            let oldest = self.blocked.remove(0);
            self.blocked_at.remove(&oldest);
        }
        self.blocked.push(client_id.to_owned());
        self.blocked_at.insert(client_id.to_owned(), unix_secs());
    }

    fn unblock(&mut self, client_id: &str) {
        self.blocked.retain(|blocked| blocked != client_id);
        self.blocked_at.remove(client_id);
    }

    /// When the client was removed. Earlier versions did not write it down: that was long ago.
    fn blocked_at(&self, client_id: &str) -> Option<u64> {
        let is_blocked = self.blocked.iter().any(|blocked| blocked == client_id);
        is_blocked.then(|| self.blocked_at.get(client_id).copied().unwrap_or_default())
    }

    /// Removes what the computer `client_id` can use here. `blocks` keeps it away until the user scans
    /// it again. Returns whether it had access.
    ///
    /// # Errors
    /// It has no access any more, but that could not be saved.
    pub fn remove_client(&mut self, client_id: &str, blocks: bool) -> Result<bool, RemoteError> {
        let is_it = |client: &ClientIdentity| client.id == client_id;
        let (gone, left) = std::mem::take(&mut self.devices)
            .into_iter()
            .partition::<Vec<_>, _>(|device| device.client.as_ref().is_some_and(is_it));
        self.devices = left;
        let had_access = !gone.is_empty();
        self.remember_ended(gone.into_iter().map(|device| device.token_hash));
        self.tickets
            .retain(|ticket| !is_it(&ticket.client) && ticket.issuer != client_id);
        if blocks {
            self.block_client(client_id);
        }
        self.save().inspect_err(|err| {
            warn!(%err, "Could not save that another computer was removed");
        })?;
        Ok(had_access)
    }

    fn remember_ended(&mut self, hashes: impl IntoIterator<Item = String>) {
        self.ended.extend(hashes);
        let too_many = self.ended.len().saturating_sub(MOST_BLOCKED);
        self.ended.drain(..too_many);
    }

    /// Whether the user ended the access `raw_token`. Only this computer can know that, so the other
    /// one learns that it asked the right one.
    pub(crate) fn was_ended(&self, raw_token: &str) -> bool {
        let hash = hex::encode(sha256_bytes(raw_token.as_bytes()));
        self.ended.contains(&hash)
    }

    /// The computer that used the access `raw_token`. `None` for one that never did: its pairing was
    /// given up before anything came of it.
    pub(crate) fn computer_with(&self, raw_token: &str) -> Option<String> {
        let device = self.devices.get(self.position_of_token(raw_token)?)?;
        let client = device.client.as_ref().filter(|_| !device.is_new)?;
        (client.kind == DeviceKind::Computer).then(|| client.id.clone())
    }

    /// Whether the client `client_id` is listed.
    pub(crate) fn has_client(&self, client_id: &str) -> bool {
        let mut clients = self.devices.iter().filter_map(|it| it.client.as_ref());
        clients.any(|client| client.id == client_id)
    }

    pub(super) fn forget_tickets_of(&mut self, device: &PairedDevice) {
        let Some(client) = &device.client else {
            return;
        };
        self.tickets
            .retain(|ticket| ticket.issuer != client.id && ticket.client != *client);
    }
}

#[cfg(test)]
mod tests;
