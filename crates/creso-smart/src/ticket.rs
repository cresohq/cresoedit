//! Lets a device use the relay. The computer signs it, and the relay knows only the public IDs of the computers it
//! serves (`smart-relay/src/ticket.js` has the same format and reads it).

use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use iroh::{EndpointId, SecretKey, Signature};

const VERSION: u8 = 1;
const DOMAIN: &[u8] = b"cresoedit smart connect ticket v1\0";
const SIGNED: usize = 1 + 32 + 4 + 32;
const LENGTH: usize = SIGNED + 64;
const ANYONE: [u8; 32] = [0; 32];

/// It is as good as a password for the relay until it expires, so `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Ticket([u8; LENGTH]);

/// This is no ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("this gives no access to a relay")]
pub struct TicketError;

impl Ticket {
    /// For `device`, or for whoever has the invitation when nobody is named.
    #[must_use]
    pub fn sign(computer: &SecretKey, device: Option<EndpointId>, expires_at_secs: u32) -> Self {
        let id = computer.public();
        let device = device.map_or(ANYONE, |device| *device.as_bytes());
        let mut signed = Vec::with_capacity(DOMAIN.len() + LENGTH);
        signed.extend_from_slice(DOMAIN);
        signed.push(VERSION);
        signed.extend_from_slice(id.as_bytes());
        signed.extend_from_slice(&expires_at_secs.to_be_bytes());
        signed.extend_from_slice(&device);
        let signature = computer.sign(&signed).to_bytes();
        signed.extend_from_slice(&signature);
        let mut bytes = [0; LENGTH];
        for (to, from) in bytes.iter_mut().zip(signed.iter().skip(DOMAIN.len())) {
            *to = *from;
        }
        Self(bytes)
    }

    /// # Errors
    /// When it is none, or nobody signed it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, TicketError> {
        let ticket = Self(bytes.try_into().map_err(|_| TicketError)?);
        let (signed, signature) = bytes.split_at_checked(SIGNED).ok_or(TicketError)?;
        let signature: [u8; 64] = signature.try_into().map_err(|_| TicketError)?;
        let message = [DOMAIN, signed].concat();
        let is_known = bytes.first() == Some(&VERSION);
        let computer = ticket.computer()?;
        let signed = computer.verify(&message, &Signature::from_bytes(&signature));
        (is_known && signed.is_ok())
            .then_some(ticket)
            .ok_or(TicketError)
    }

    /// # Errors
    /// See [`Self::from_bytes`].
    pub fn read(text: &str) -> Result<Self, TicketError> {
        let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| TicketError)?;
        Self::from_bytes(&bytes)
    }

    /// Who signed it.
    ///
    /// # Errors
    /// When that is no identity.
    pub fn computer(&self) -> Result<EndpointId, TicketError> {
        let id = self.0.get(1..33).and_then(|id| id.try_into().ok());
        let id: &[u8; 32] = id.ok_or(TicketError)?;
        EndpointId::from_bytes(id).map_err(|_| TicketError)
    }

    /// Seconds since 1970.
    #[must_use]
    pub fn expires_at_secs(&self) -> u64 {
        let bytes = self.0.get(33..37).and_then(|bytes| bytes.try_into().ok());
        bytes.map_or(0, |bytes| u64::from(u32::from_be_bytes(bytes)))
    }

    #[must_use]
    pub fn is_for_anyone(&self) -> bool {
        self.0.get(37..69) == Some(&ANYONE)
    }

    pub(crate) const fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// For the relay, the paired device, and the private file it keeps.
    #[must_use]
    pub fn expose(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }
}

impl fmt::Debug for Ticket {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Ticket(…)")
    }
}

/// The time `after` from now, in seconds since 1970.
pub(crate) fn expires_in(after: Duration) -> u32 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let at = now.unwrap_or_default().saturating_add(after);
    u32::try_from(at.as_secs()).unwrap_or(u32::MAX)
}
