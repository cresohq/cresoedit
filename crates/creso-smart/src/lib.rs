//! Smart Connect: reaches a paired computer across networks, in the local network, over the internet, or through a
//! relay of our own. Only test builds have it (feature `smart-connect` of the programs).
//!
//! It is a way to the Remote Companion and nothing else. The other side is the computer whose identity was in the
//! invitation, or there is no connection. Through it goes the HTTP of the Companion, which decides what a device may
//! do. Nothing is asked of a service but the one relay the user names: no discovery, no public relays.

mod access;
mod host;
mod http;
mod invitation;
mod line;
mod on_demand;
mod path;
mod relay;
mod ticket;

#[cfg(test)]
mod tests;

pub use access::{Access, Invited, PairingError, WAY_ROUTE, Way};
pub use host::{Admit, Arrived, Host, HostOptions, Peer, read_key, write_key};
pub use http::{Answer, HttpError, request};
pub use invitation::{Invitation, InvitationError};
pub use iroh::{EndpointId, SecretKey};
pub use line::{Line, LineError, Reach};
pub use on_demand::{Event, OnDemand, Used};
pub use path::{Path, classify_address, networks};
pub use relay::{RelayAddress, RelayError, RelayState};
pub use ticket::{Ticket, TicketError};

/// What both sides speak: the HTTP of the Remote Companion, one connection of it per stream.
const ALPN: &[u8] = b"cresoedit/companion/1";
/// The host does not know this device, or removed it. Nothing else helps but pairing again.
const CLOSE_NOT_PAIRED: u32 = 1;
/// The host has enough connections.
const CLOSE_BUSY: u32 = 2;

/// Both halves of a stream, as one connection.
pub type Stream = tokio::io::Join<iroh::endpoint::RecvStream, iroh::endpoint::SendStream>;
