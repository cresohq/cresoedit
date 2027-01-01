//! The side of the device: one connection to one computer.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::StreamExt as _;
use iroh::endpoint::{
    ApplicationClose, ConnectError, ConnectingError, Connection, ConnectionError,
};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tracing::debug;

use crate::path::selected;
use crate::relay::{builder, keep_relay};
use crate::{
    ALPN, CLOSE_NOT_PAIRED, Invitation, InvitationError, Path, RelayAddress, RelayState, Stream,
    Ticket,
};

const CONNECTS_WITHIN: Duration = Duration::from_secs(15);

/// How to reach one computer. `Debug` shows no secret: both keys hide theirs.
#[derive(Debug, Clone)]
pub struct Reach {
    /// The only computer that may answer.
    pub computer: EndpointId,
    pub relay: RelayAddress,
    pub ticket: Ticket,
    /// Where it was in its own network.
    pub addresses: Vec<SocketAddr>,
    /// The identity of this device at that computer, and nowhere else.
    pub secret: SecretKey,
    /// For tests: nothing goes straight to the other computer.
    pub only_relay: bool,
}

/// Why there is no connection.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    /// The computer itself said that it does not know this device. Trying again does not help.
    #[error("the computer does not know this device")]
    NotPaired,
    #[error("no answer")]
    NoAnswer,
    #[error("{0}")]
    Network(String),
}

impl Reach {
    /// The way to the computer of `invitation`, with a new identity for this device.
    ///
    /// # Errors
    /// When the invitation has no identity of a computer.
    pub fn invited(invitation: &Invitation) -> Result<Self, InvitationError> {
        Ok(Self {
            computer: invitation.computer()?,
            relay: invitation.relay.clone(),
            ticket: invitation.ticket.clone(),
            addresses: invitation.addresses.clone(),
            secret: SecretKey::generate(),
            only_relay: false,
        })
    }
}

/// A connection to the computer, and to no other. Dropping it ends it.
#[derive(Debug)]
pub struct Line {
    endpoint: Endpoint,
    connection: Connection,
    path: watch::Receiver<Option<Path>>,
    _tasks: JoinSet<()>,
}

impl Line {
    /// Connects. The identity of the computer is proved before this returns.
    ///
    /// # Errors
    /// See [`LineError`].
    pub async fn open(reach: &Reach) -> Result<Self, LineError> {
        let endpoint = builder(Some((&reach.relay, &reach.ticket)), !reach.only_relay)
            .secret_key(reach.secret.clone())
            .bind()
            .await
            .map_err(|error| LineError::Network(error.to_string()))?;
        let mut address =
            EndpointAddr::new(reach.computer).with_relay_url(reach.relay.url().clone());
        if !reach.only_relay {
            for at in &reach.addresses {
                address = address.with_ip_addr(*at);
            }
        }
        let connecting = timeout(CONNECTS_WITHIN, endpoint.connect(address, ALPN)).await;
        let connection = match connecting {
            // The handshake is over before the computer looked who is there. Without its welcome, a refusal
            // would only show as a broken stream later.
            Ok(Ok(connection)) => match timeout(CONNECTS_WITHIN, connection.accept_uni()).await {
                Ok(Ok(_welcome)) => connection,
                Ok(Err(error)) => {
                    endpoint.close().await;
                    return Err(ended(&error));
                }
                Err(_) => {
                    endpoint.close().await;
                    return Err(LineError::NoAnswer);
                }
            },
            Ok(Err(error)) => {
                endpoint.close().await;
                return Err(connect_error(&error));
            }
            Err(_) => {
                endpoint.close().await;
                return Err(LineError::NoAnswer);
            }
        };
        let (says, path) = watch::channel(selected(&connection).await);
        let mut tasks = JoinSet::new();
        tasks.spawn(follow_path(connection.clone(), says));
        let ticket = reach.ticket.clone();
        let (relay_is, _) = watch::channel(RelayState::Connecting);
        let make = move || ticket.clone();
        tasks.spawn(keep_relay(
            endpoint.clone(),
            reach.relay.clone(),
            make,
            relay_is,
        ));
        Ok(Self {
            endpoint,
            connection,
            path,
            _tasks: tasks,
        })
    }

    /// A new connection of HTTP to the Companion there.
    ///
    /// # Errors
    /// When the connection ended.
    pub async fn stream(&self) -> Result<Stream, LineError> {
        let opened = self.connection.open_bi().await;
        let (send, receive) = opened.map_err(|error| ended(&error))?;
        Ok(tokio::io::join(receive, send))
    }

    /// The way the data takes, with every change. `None` while that is not known, and after the end.
    #[must_use]
    pub fn path(&self) -> watch::Receiver<Option<Path>> {
        self.path.clone()
    }

    /// Whether the computer ended the connection because this device is not paired, or not any more.
    #[must_use]
    pub fn is_refused(&self) -> bool {
        let reason = self.connection.close_reason();
        reason.is_some_and(|reason| ended(&reason) == LineError::NotPaired)
    }

    /// Waits for the end of the connection.
    pub async fn ended(&self) -> LineError {
        ended(&self.connection.closed().await)
    }

    /// Says that the network of this device is another one now, where the system does not tell.
    pub async fn network_changed(&self) {
        self.endpoint.network_change().await;
    }

    /// Ends it and tells the other side.
    pub async fn close(&self) {
        self.connection.close(0_u32.into(), b"");
        self.endpoint.close().await;
    }
}

async fn follow_path(connection: Connection, says: watch::Sender<Option<Path>>) {
    let mut paths = connection.paths_stream();
    loop {
        let ended = tokio::select! {
            change = paths.next() => change.is_none(),
            _ = connection.closed() => true,
        };
        let now = if ended {
            None
        } else {
            selected(&connection).await
        };
        says.send_if_modified(|path| {
            let changed = *path != now;
            if changed {
                debug!(path = ?now, "The way to the computer changed");
                *path = now;
            }
            changed
        });
        if ended {
            return;
        }
    }
}

fn connect_error(error: &ConnectError) -> LineError {
    match error {
        ConnectError::Connecting {
            source: ConnectingError::ConnectionError { source, .. },
            ..
        }
        | ConnectError::Connection { source, .. } => ended(source),
        error => LineError::Network(error.to_string()),
    }
}

fn ended(error: &ConnectionError) -> LineError {
    match error {
        ConnectionError::ApplicationClosed(ApplicationClose { error_code, .. })
            if *error_code == CLOSE_NOT_PAIRED.into() =>
        {
            LineError::NotPaired
        }
        ConnectionError::TimedOut => LineError::NoAnswer,
        error => LineError::Network(error.to_string()),
    }
}
