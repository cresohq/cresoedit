//! What a paired device keeps about one computer: how to get there, and what signs it in.

use std::fmt;
use std::net::SocketAddr;

use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::{
    Answer, Invitation, InvitationError, Line, LineError, Reach, RelayAddress, Ticket, request,
};

/// The route that only a connection of Smart Connect has. The computer names there how it is reached from now on.
pub const WAY_ROUTE: &str = "/api/smart/v1/way";
const FORMAT: u32 = 1;

/// How a computer is reached from now on. It tells a paired device with each connection, because its network, the
/// relay, and the ticket change.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    pub relay: String,
    pub ticket: String,
    pub addresses: Vec<SocketAddr>,
}

impl fmt::Debug for Way {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Way(…)")
    }
}

/// The access of this device to one computer. It is a secret as a whole, so `Debug` shows nothing of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Access {
    /// What the Companion knows this device by.
    pub token: String,
    reach: Saved,
    /// For tests: everything goes through the relay.
    pub only_relay: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Saved {
    relay: RelayAddress,
    ticket: Ticket,
    addresses: Vec<SocketAddr>,
    secret: [u8; 32],
}

/// The form in the private file of a device.
#[derive(Serialize, Deserialize)]
struct Written {
    smart: u32,
    token: String,
    secret: String,
    #[serde(flatten)]
    way: Way,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    only_relay: bool,
}

/// Why a device was not paired.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairingError {
    #[error(transparent)]
    Invitation(#[from] InvitationError),
    /// The invitation ran out, or somebody used it.
    #[error("the invitation was used or ran out")]
    Used,
    #[error("too many attempts")]
    TooOften,
    /// It answered something a Companion with Smart Connect does not say.
    #[error("the computer gave an answer that is not understood")]
    Answer,
    #[error("{0}")]
    NotReachable(String),
}

impl From<LineError> for PairingError {
    fn from(error: LineError) -> Self {
        match error {
            // It lets strangers in only while an invitation is good.
            LineError::NotPaired => Self::Used,
            error => Self::NotReachable(error.to_string()),
        }
    }
}

/// Logs why something is not understood, without the text: it has secrets.
fn unreadable(error: &serde_json::Error) {
    warn!(kind = ?error.classify(), at = error.column(), "Smart Connect does not understand something");
}

/// Who pairs.
#[derive(Debug, Clone, Copy)]
pub struct Newcomer<'a> {
    /// What the computer lists it as.
    pub label: &'a str,
    /// Names it in every program, also when it pairs again. Not secret.
    pub client_id: Option<&'a str>,
    /// `phone` or `computer`.
    pub kind: &'a str,
}

#[derive(Serialize)]
struct Asks<'a> {
    code: &'a str,
    device_label: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_id: Option<&'a str>,
    kind: &'a str,
}

#[derive(Deserialize)]
struct Paired {
    token: String,
    #[serde(default)]
    host_id: Option<String>,
    #[serde(default)]
    connects: bool,
}

/// What a computer gave the device it invited.
#[derive(Debug)]
pub struct Invited {
    pub access: Access,
    /// What the computer calls itself in every program.
    pub host_id: Option<String>,
    /// Whether this device may bring others along there.
    pub connects: bool,
}

impl Access {
    /// Pairs this device. The code leaves it only after the computer of the invitation proved who it is.
    ///
    /// # Errors
    /// See [`PairingError`]. Nothing is kept then.
    pub async fn pair(
        invitation: &Invitation,
        newcomer: Newcomer<'_>,
    ) -> Result<Invited, PairingError> {
        if invitation.is_over() {
            return Err(PairingError::Used);
        }
        let reach = Reach::invited(invitation)?;
        let line = Line::open(&reach).await?;
        let paired = Self::pair_over(&line, &reach, invitation, newcomer).await;
        line.close().await;
        paired
    }

    async fn pair_over(
        line: &Line,
        reach: &Reach,
        invitation: &Invitation,
        newcomer: Newcomer<'_>,
    ) -> Result<Invited, PairingError> {
        let broke = |error: &dyn fmt::Display| {
            if line.is_refused() {
                PairingError::Used
            } else {
                PairingError::NotReachable(error.to_string())
            }
        };
        let asks = Asks {
            code: &invitation.code,
            device_label: newcomer.label,
            client_id: newcomer.client_id,
            kind: newcomer.kind,
        };
        let asks = serde_json::to_vec(&asks).inspect_err(unreadable);
        let asks = asks.map_err(|_| PairingError::Answer)?;
        let answer = request(line.stream().await?, "/api/v1/pair", None, Some(asks)).await;
        let answer = answer.map_err(|error| broke(&error))?;
        match answer.status {
            200 => {}
            401 => return Err(PairingError::Used),
            429 => return Err(PairingError::TooOften),
            _ => return Err(PairingError::Answer),
        }
        let paired = serde_json::from_slice::<Paired>(&answer.body).inspect_err(unreadable);
        let paired = paired.map_err(|_| PairingError::Answer)?;
        let invited = Self {
            token: paired.token,
            reach: Saved {
                relay: reach.relay.clone(),
                ticket: reach.ticket.clone(),
                addresses: reach.addresses.clone(),
                secret: reach.secret.to_bytes(),
            },
            only_relay: false,
        };
        match invited.ask_way(line).await {
            Ok(way) => {
                let access = invited.with(&way).ok_or(PairingError::Answer)?;
                Ok(Invited {
                    access,
                    host_id: paired.host_id,
                    connects: paired.connects,
                })
            }
            Err(error) => {
                // Nobody has the token now, so the computer should not list this device.
                invited.sign_out_over(line).await;
                Err(error)
            }
        }
    }

    async fn ask_way(&self, line: &Line) -> Result<Way, PairingError> {
        let answer = request(line.stream().await?, WAY_ROUTE, Some(&self.token), None).await;
        let answer = answer.map_err(|error| PairingError::NotReachable(error.to_string()))?;
        if answer.status != 200 {
            return Err(PairingError::Answer);
        }
        let way = serde_json::from_slice(&answer.body).inspect_err(unreadable);
        way.map_err(|_| PairingError::Answer)
    }

    /// `None` when the way is not usable, or leads to another computer.
    fn with(&self, way: &Way) -> Option<Self> {
        let ticket = Ticket::read(&way.ticket).ok()?;
        let is_same = ticket.computer().ok()? == self.reach.ticket.computer().ok()?;
        let relay = RelayAddress::read(&way.relay).ok()?;
        let mut addresses = way.addresses.clone();
        addresses.truncate(4);
        is_same.then(|| Self {
            token: self.token.clone(),
            reach: Saved {
                relay,
                ticket,
                addresses,
                secret: self.reach.secret,
            },
            only_relay: self.only_relay,
        })
    }

    /// Asks over `line` how the computer is reached from now on. `None` when that is as before, or when it does not
    /// say; the connection works without it.
    pub async fn renewed(&self, line: &Line) -> Option<Self> {
        let way = self.ask_way(line).await;
        let way =
            way.inspect_err(|error| debug!(%error, "The computer does not say how it is reached"));
        self.with(&way.ok()?).filter(|renewed| renewed != self)
    }

    /// Sends one request to the computer over a connection of its own: a `POST` with `json`, or a `GET` without.
    ///
    /// # Errors
    /// When the computer cannot be reached, or removed this device.
    pub async fn ask(&self, route: &str, json: Option<Vec<u8>>) -> Result<Answer, LineError> {
        let reach = self
            .reach()
            .map_err(|error| LineError::Network(error.to_string()))?;
        let line = Line::open(&reach).await?;
        let answer = match line.stream().await {
            Ok(stream) => request(stream, route, Some(&self.token), json)
                .await
                .map_err(|error| LineError::Network(error.to_string())),
            Err(error) => Err(error),
        };
        line.close().await;
        answer
    }

    /// Ends the pairing. Returns whether the computer knows.
    pub async fn sign_out(&self) -> bool {
        let Ok(reach) = self.reach() else {
            return false;
        };
        match Line::open(&reach).await {
            Ok(line) => {
                let ended = self.sign_out_over(&line).await;
                line.close().await;
                ended
            }
            // It ended it before.
            Err(error) => error == LineError::NotPaired,
        }
    }

    async fn sign_out_over(&self, line: &Line) -> bool {
        let Ok(stream) = line.stream().await else {
            return false;
        };
        let answer = request(
            stream,
            "/api/v1/logout",
            Some(&self.token),
            Some(Vec::new()),
        )
        .await;
        // The computer may end the connection with the pairing, before it answers.
        answer.map_or_else(|_| line.is_refused(), |answer| answer.status == 200)
    }

    /// For tests: whether everything goes through the relay.
    #[must_use]
    pub const fn with_only_relay(mut self, only_relay: bool) -> Self {
        self.only_relay = only_relay;
        self
    }

    /// # Errors
    /// When there is no identity of a computer in it.
    pub fn reach(&self) -> Result<Reach, InvitationError> {
        let computer = self.reach.ticket.computer();
        Ok(Reach {
            computer: computer.map_err(|_| InvitationError::Damaged)?,
            relay: self.reach.relay.clone(),
            ticket: self.reach.ticket.clone(),
            addresses: self.reach.addresses.clone(),
            secret: SecretKey::from_bytes(&self.reach.secret),
            only_relay: self.only_relay,
        })
    }

    /// The identity of the computer, which is no secret.
    #[must_use]
    pub fn computer(&self) -> String {
        self.reach
            .ticket
            .computer()
            .map_or_else(|_| String::new(), |id| id.to_string())
    }

    /// Whether `text` is meant to be one.
    #[must_use]
    pub fn is_one(text: &str) -> bool {
        text.trim_start().starts_with('{')
    }

    /// Reads what [`Self::expose`] wrote. `None` when it is damaged or of a newer version.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        let written = serde_json::from_str::<Written>(text).inspect_err(unreadable);
        let written = written.ok()?;
        let secret: [u8; 32] = hex::decode(&written.secret).ok()?.try_into().ok()?;
        let access = Self {
            token: written.token,
            reach: Saved {
                relay: RelayAddress::read(&written.way.relay).ok()?,
                ticket: Ticket::read(&written.way.ticket).ok()?,
                addresses: written.way.addresses,
                secret,
            },
            only_relay: written.only_relay,
        };
        (written.smart == FORMAT && !access.token.is_empty()).then_some(access)
    }

    /// Everything, for the private file of this device only. It has one line and no spaces.
    #[must_use]
    pub fn expose(&self) -> String {
        let written = Written {
            smart: FORMAT,
            token: self.token.clone(),
            secret: hex::encode(self.reach.secret),
            way: Way {
                relay: self.reach.relay.to_string(),
                ticket: self.reach.ticket.expose(),
                addresses: self.reach.addresses.clone(),
            },
            only_relay: self.only_relay,
        };
        let written = serde_json::to_string(&written).inspect_err(unreadable);
        written.unwrap_or_default()
    }
}

impl fmt::Debug for Access {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Access(…)")
    }
}
