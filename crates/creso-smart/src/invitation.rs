//! What a computer shows to be paired with: as a QR code, or to copy and send in private.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use iroh::EndpointId;

use crate::ticket::expires_in;
use crate::{RelayAddress, Ticket};

/// Nobody mistakes it for an address, and no browser opens it.
const PREFIX: &str = "CRESO-CONNECT-1.";
const MOST_ADDRESSES: usize = 4;
const LONGEST: usize = 1024;

/// Everything a new device needs to reach the computer and to be let in once. Whoever has it can pair, so `Debug`
/// shows no secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    /// Signed by the computer, so its identity is in here as well.
    pub ticket: Ticket,
    pub relay: RelayAddress,
    /// Where it is in its own network.
    pub addresses: Vec<SocketAddr>,
    /// The one-time code of the Companion.
    pub code: String,
}

/// Why a text is no invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvitationError {
    /// It is something else, for example an address.
    #[error("this is no invitation")]
    Other,
    /// A part is missing or was changed.
    #[error("the invitation is damaged")]
    Damaged,
}

impl Invitation {
    /// Whether `text` is meant to be one.
    #[must_use]
    pub fn is_one(text: &str) -> bool {
        own_part(text).starts_with(PREFIX)
    }

    /// # Errors
    /// See [`InvitationError`].
    pub fn read(text: &str) -> Result<Self, InvitationError> {
        let text = own_part(text)
            .strip_prefix(PREFIX)
            .ok_or(InvitationError::Other)?;
        if text.len() > LONGEST {
            return Err(InvitationError::Damaged);
        }
        // Mail programs break long lines.
        let text: String = text.split_whitespace().collect();
        let bytes = URL_SAFE_NO_PAD.decode(text).ok();
        bytes
            .and_then(|bytes| Self::from_bytes(&bytes))
            .ok_or(InvitationError::Damaged)
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (ticket, rest) = bytes.split_at_checked(133)?;
        let ticket = Ticket::from_bytes(ticket).ok()?;
        let (relay, rest) = take_text(rest)?;
        let (code, mut rest) = take_text(rest)?;
        let mut addresses = Vec::new();
        while let Some((kind, after)) = rest.split_first() {
            let (ip, after): (IpAddr, _) = match kind {
                4 => after
                    .split_first_chunk::<4>()
                    .map(|(ip, rest)| ((*ip).into(), rest))?,
                6 => after
                    .split_first_chunk::<16>()
                    .map(|(ip, rest)| ((*ip).into(), rest))?,
                _ => return None,
            };
            let (port, after) = after.split_first_chunk::<2>()?;
            addresses.push(SocketAddr::new(ip, u16::from_be_bytes(*port)));
            rest = after;
        }
        let is_right =
            ticket.is_for_anyone() && !code.is_empty() && addresses.len() <= MOST_ADDRESSES;
        is_right.then_some(Self {
            ticket,
            relay: RelayAddress::read(relay).ok()?,
            addresses,
            code: code.to_owned(),
        })
    }

    /// Whether its time is over, as far as this device knows the time.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.ticket.expires_at_secs() < u64::from(expires_in(Duration::ZERO))
    }

    /// # Errors
    /// When the ticket in it has no identity.
    pub fn computer(&self) -> Result<EndpointId, InvitationError> {
        self.ticket.computer().map_err(|_| InvitationError::Damaged)
    }
}

/// The text of the invitation. It is for the other device only.
impl fmt::Display for Invitation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = self.ticket.as_bytes().to_vec();
        for text in [&*self.relay.to_string(), &*self.code] {
            bytes.push(u8::try_from(text.len()).map_err(|_| fmt::Error)?);
            bytes.extend_from_slice(text.as_bytes());
        }
        for address in self.addresses.iter().take(MOST_ADDRESSES) {
            match address.ip() {
                IpAddr::V4(ip) => {
                    bytes.push(4);
                    bytes.extend_from_slice(&ip.octets());
                }
                IpAddr::V6(ip) => {
                    bytes.push(6);
                    bytes.extend_from_slice(&ip.octets());
                }
            }
            bytes.extend_from_slice(&address.port().to_be_bytes());
        }
        write!(formatter, "{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes))
    }
}

impl fmt::Debug for Invitation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Invitation(…)")
    }
}

/// The invitation in `text`, which may be the link of a QR code with the invitation behind its `#`.
fn own_part(text: &str) -> &str {
    let text = text.trim();
    match text.split_once('#') {
        Some((link, rest)) if link.starts_with("http") => rest,
        _ => text,
    }
}

fn take_text(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let (length, rest) = bytes.split_first()?;
    let (text, rest) = rest.split_at_checked(usize::from(*length))?;
    Some((std::str::from_utf8(text).ok()?, rest))
}
