//! Automatic connections between the user's devices: `/api/v1/connect/…`.
//!
//! A phone that paired with two computers asks each for a ticket for the other one and hands it
//! over (`tickets`, `offers`). A phone that paired with one computer asks it for the others it
//! knows (`join`). Every ticket is for one client, which redeems it at `/api/v1/pair`.

use serde::{Deserialize, Serialize};

use crate::Reply;
use crate::auth::ConnectError;

/// What `GET /api/v1/me` says to a phone that may bring other devices along.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectDto {
    /// The computers this one can introduce the phone to.
    pub computers: Vec<KnownComputerDto>,
}

/// A computer another one knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownComputerDto {
    /// Its ID. Two computers may have the same name.
    pub host_id: String,
    /// What it is called.
    pub name: String,
}

/// Request payload for `POST /api/v1/connect/tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketRequest {
    /// The client that may use the ticket.
    pub client_id: String,
    /// How many seconds ago the user scanned the code that made the phone ask. Older phones do not
    /// say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_ago_secs: Option<u64>,
}

/// Response payload for `POST /api/v1/connect/tickets`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketResponse {
    /// Takes the place of a pairing code, once and only for that client.
    pub ticket: String,
    /// The computer that made it.
    pub host_id: String,
    /// What it is called.
    pub host_name: String,
    /// Where it believes to be reachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The same ticket as an invitation of Smart Connect, which works from any network. Only where
    /// Smart Connect runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invitation: Option<String>,
}

/// A computer that lets another device in: request payload for `POST /api/v1/connect/offers` and
/// response payload for `POST /api/v1/connect/join`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntroductionDto {
    /// The computer that made the ticket.
    pub host_id: String,
    /// What it is called.
    pub name: String,
    /// Where it may be reached, the best address first.
    pub addresses: Vec<String>,
    /// Its one-time ticket.
    pub ticket: String,
    /// The same ticket as an invitation of Smart Connect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invitation: Option<String>,
    /// How many seconds ago the user scanned the code that made the phone say this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_ago_secs: Option<u64>,
}

impl std::fmt::Debug for TicketResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TicketResponse")
            .field("host_id", &self.host_id)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for IntroductionDto {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IntroductionDto")
            .field("host_id", &self.host_id)
            .field("addresses", &self.addresses)
            .finish_non_exhaustive()
    }
}

/// Response payload for `POST /api/v1/connect/offers`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferResponse {
    /// `false` while the other computer does not answer: this one tries again later.
    pub connected: bool,
}

/// Request payload for `POST /api/v1/connect/join`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequest {
    /// The computer the phone wants to use as well.
    pub host_id: String,
}

/// What the chat manager does for automatic connections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectCall {
    /// A phone introduces another computer. The answer says whether it is connected already.
    Offer {
        /// The other computer with its ticket for this one.
        offer: IntroductionDto,
        /// When the user scanned the code that led to this, in Unix time.
        scanned_at_secs: u64,
        /// Pending HTTP response.
        reply: Reply<Result<bool, ConnectError>>,
    },
    /// A phone wants to use a computer this one knows.
    Join {
        /// The ID of the phone.
        client_id: String,
        /// When the user paired it here, in Unix time.
        paired_at_secs: u64,
        /// The other computer.
        host_id: String,
        /// Pending HTTP response.
        reply: Reply<Result<IntroductionDto, ConnectError>>,
    },
    /// Another computer signed out of this one: its user removed this one there.
    Left {
        /// The ID of that computer.
        host_id: String,
    },
}
