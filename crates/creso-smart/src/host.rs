//! The side of the computer: it takes connections from paired devices, and from anyone while it shows an invitation.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iroh::endpoint::{Connection, ConnectionError, Incoming, VarInt};
use iroh::{Endpoint, EndpointId, SecretKey};
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};
use tracing::{debug, warn};

use crate::relay::{builder, keep_relay};
use crate::ticket::expires_in;
use crate::{
    ALPN, CLOSE_BUSY, CLOSE_NOT_PAIRED, Invitation, LineError, RelayAddress, RelayState, Route,
    Stream, Ticket,
};

/// Devices connected at the same time, each with one or a few connections.
const MOST_CONNECTIONS: usize = 16;
/// Connections at the same time that are not paired yet, so that they never use up those of paired devices.
const MOST_GUESTS: usize = 4;
/// How long a device may take to pair, once it is connected.
const GUEST_STAYS: Duration = Duration::from_mins(1);
const HANDSHAKE_WITHIN: Duration = Duration::from_secs(15);
/// A paired device gets a new one each time it connects. Long enough for one that is rarely used: without a
/// ticket, it reaches this computer in the local network only. Access ends when the computer revokes it, not here.
const TICKET_LASTS: Duration = Duration::from_hours(180 * 24);
/// The ticket of this computer for itself. It works only together with its key, and iroh keeps the one it started with
/// for as long as the connection to the relay lasts.
const OWN_TICKET_LASTS: Duration = Duration::from_hours(10 * 365 * 24);
/// For clocks that are not exactly right. The code of the Companion ends on time.
const INVITATION_LASTS_LONGER: Duration = Duration::from_mins(1);
/// How often a connection that is not paired yet is looked at. Those of paired devices need no clock.
const LOOKS_AGAIN: Duration = Duration::from_secs(20);

/// Who a device is for the Companion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    Paired,
    /// Nobody, but there is an invitation that it may use.
    Invited,
    No,
}

/// What a computer needs to be reached.
#[derive(Debug, Clone)]
pub struct HostOptions {
    /// Its identity, which stays the same for the devices that know it.
    pub secret: SecretKey,
    pub relay: RelayAddress,
}

/// Who is on the other end of a connection: the identity it proved, and not what it says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer(pub EndpointId);

/// One connection of HTTP.
#[derive(Debug)]
pub struct Arrived {
    pub peer: Peer,
    pub stream: Stream,
    pub route: Route,
}

/// Dropping it ends all connections.
#[derive(Debug)]
pub struct Host {
    endpoint: Endpoint,
    options: HostOptions,
    connections: Connections,
    relay_is: watch::Receiver<RelayState>,
    _tasks: JoinSet<()>,
}

type Connections = Arc<Mutex<BTreeMap<usize, Served>>>;

#[derive(Debug)]
struct Served {
    connection: Connection,
    /// It was a paired device once. An invitation that is shown later is not for this connection.
    was_paired: bool,
}

/// Decides whether a device may say anything at all.
type Admits = Arc<dyn Fn(EndpointId) -> Admit + Send + Sync>;

impl Host {
    /// Takes connections from now on, from whom `admits` lets in, and puts their streams into the returned queue.
    ///
    /// # Errors
    /// When the network cannot be used.
    pub async fn start(
        options: HostOptions,
        admits: impl Fn(EndpointId) -> Admit + Send + Sync + 'static,
    ) -> Result<(Self, mpsc::Receiver<Arrived>), LineError> {
        let own = own_ticket(&options.secret);
        let endpoint = builder(Some((&options.relay, &own)), true)
            .secret_key(options.secret.clone())
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .map_err(|error| LineError::Network(error.to_string()))?;
        let (hands, arrived) = mpsc::channel(8);
        let connections = Connections::default();
        let mut tasks = JoinSet::new();
        let secret = options.secret.clone();
        let (says, relay_is) = watch::channel(RelayState::Connecting);
        let make = move || own_ticket(&secret);
        tasks.spawn(keep_relay(
            endpoint.clone(),
            options.relay.clone(),
            make,
            says,
        ));
        tasks.spawn(accept(
            endpoint.clone(),
            Arc::new(admits),
            hands,
            Arc::clone(&connections),
        ));
        let host = Self {
            endpoint,
            options,
            connections,
            relay_is,
            _tasks: tasks,
        };
        Ok((host, arrived))
    }

    /// The identity of this computer.
    #[must_use]
    pub fn id(&self) -> EndpointId {
        self.endpoint.id()
    }

    /// The invitation with the one-time `code`, which the Companion takes for `lasts`.
    #[must_use]
    pub fn invitation(&self, code: &str, lasts: Duration) -> Invitation {
        let expires = expires_in(lasts + INVITATION_LASTS_LONGER);
        Invitation {
            ticket: Ticket::sign(&self.options.secret, None, expires),
            relay: self.options.relay.clone(),
            addresses: self.addresses(),
            code: code.to_owned(),
        }
    }

    /// Where a paired device finds this computer from now on.
    #[must_use]
    pub fn ticket_for(&self, device: EndpointId) -> Ticket {
        Ticket::sign(&self.options.secret, Some(device), expires_in(TICKET_LASTS))
    }

    /// How the relay is, with every change.
    #[must_use]
    pub fn relay_state(&self) -> watch::Receiver<RelayState> {
        self.relay_is.clone()
    }

    #[must_use]
    pub const fn relay(&self) -> &RelayAddress {
        &self.options.relay
    }

    /// Its addresses in its own networks, the likeliest first. Public ones stay out: a relay or an address of a
    /// guest network says enough.
    #[must_use]
    pub fn addresses(&self) -> Vec<SocketAddr> {
        let address = self.endpoint.addr();
        let mut local: Vec<_> = address
            .ip_addrs()
            .filter(|at| is_local(at.ip()))
            .copied()
            .collect();
        let main = main_address();
        local.sort_by_key(|at| (rank(at.ip(), main), *at));
        if self.options.relay.is_here() {
            // A test, with both sides on this computer, which may be in no network.
            let bound = self
                .endpoint
                .bound_sockets()
                .into_iter()
                .filter(SocketAddr::is_ipv4);
            let here = bound.map(|at| (Ipv4Addr::LOCALHOST, at.port()).into());
            local.splice(0..0, here);
        }
        local.truncate(4);
        local
    }

    /// Ends the connections of devices that are not let in any more.
    pub fn end_others(&self, admits: impl Fn(EndpointId) -> Admit) {
        let connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for served in connections.values() {
            let connection = &served.connection;
            let stays = match admits(connection.remote_id()) {
                Admit::Paired => true,
                Admit::Invited => !served.was_paired,
                Admit::No => false,
            };
            if !stays {
                connection.close(VarInt::from_u32(CLOSE_NOT_PAIRED), b"not paired");
            }
        }
    }

    /// Ends all connections and says so to the other side.
    pub async fn end(&self) {
        self.endpoint.close().await;
    }
}

/// The identity of a computer as text, for its private file.
#[must_use]
pub fn write_key(key: &SecretKey) -> String {
    hex::encode(key.to_bytes())
}

/// Reads what [`write_key`] wrote.
#[must_use]
pub fn read_key(text: &str) -> Option<SecretKey> {
    let bytes: [u8; 32] = hex::decode(text.trim()).ok()?.try_into().ok()?;
    Some(SecretKey::from_bytes(&bytes))
}

fn own_ticket(secret: &SecretKey) -> Ticket {
    Ticket::sign(secret, Some(secret.public()), expires_in(OWN_TICKET_LASTS))
}

/// The address this computer reaches other networks with. Asks the system only: nothing is sent.
fn main_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(1, 1, 1, 1), 80)).ok()?;
    socket.local_addr().ok().map(|address| address.ip())
}

/// The lower, the likelier others reach it. Only a few addresses go into an invitation, and the
/// networks of containers, which lead nowhere, must not push out the real one.
fn rank(address: IpAddr, main: Option<IpAddr>) -> u8 {
    match address {
        address if Some(address) == main => 0,
        IpAddr::V4(address) if address.is_link_local() => 4,
        IpAddr::V4(address) if matches!(address.octets(), [172, 17..=31, ..]) => 2,
        IpAddr::V4(_) => 1,
        IpAddr::V6(_) => 3,
    }
}

const fn is_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_private() || address.is_link_local(),
        IpAddr::V6(address) => address.is_unique_local(),
    }
}

async fn accept(
    endpoint: Endpoint,
    admits: Admits,
    says: mpsc::Sender<Arrived>,
    connections: Connections,
) {
    let free = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    let guests = Arc::new(Semaphore::new(MOST_GUESTS));
    let mut served = JoinSet::new();
    while let Some(incoming) = endpoint.accept().await {
        while served.try_join_next().is_some() {}
        let Ok(permit) = Arc::clone(&free).try_acquire_owned() else {
            debug!("Too many connections of devices");
            incoming.refuse();
            continue;
        };
        let (admits, says) = (Arc::clone(&admits), says.clone());
        let (connections, guests) = (Arc::clone(&connections), Arc::clone(&guests));
        served.spawn(async move {
            serve(incoming, admits, says, &connections, &guests).await;
            drop(permit);
        });
    }
}

/// Says that the device is let in. It waits for this, because the handshake alone does not tell.
async fn welcome(connection: &Connection) -> Result<(), ConnectionError> {
    let mut says = connection.open_uni().await?;
    // When these fail, the connection ended, and the next step says why.
    let _ = says.write_all(b"1").await;
    let _ = says.finish();
    Ok(())
}

async fn serve(
    incoming: Incoming,
    admits: Admits,
    says: mpsc::Sender<Arrived>,
    connections: &Connections,
    guests: &Arc<Semaphore>,
) {
    let connection = match timeout(HANDSHAKE_WITHIN, incoming).await {
        Ok(Ok(connection)) => connection,
        Ok(Err(error)) => {
            debug!(%error, "A device did not connect");
            return;
        }
        Err(_) => return,
    };
    let peer = connection.remote_id();
    let admitted = admits(peer);
    if admitted == Admit::No {
        debug!("A device that is not paired was sent away");
        connection.close(VarInt::from_u32(CLOSE_NOT_PAIRED), b"not paired");
        // Otherwise the reason may not arrive.
        let _ = timeout(Duration::from_secs(2), connection.closed()).await;
        return;
    }
    let mut guest = if admitted == Admit::Invited {
        let Ok(permit) = Arc::clone(guests).try_acquire_owned() else {
            debug!("Too many devices that are not paired");
            connection.close(VarInt::from_u32(CLOSE_BUSY), b"busy");
            let _ = timeout(Duration::from_secs(2), connection.closed()).await;
            return;
        };
        Some((permit, Instant::now() + GUEST_STAYS))
    } else {
        None
    };
    let key = connection.stable_id();
    let lock = || connections.lock().unwrap_or_else(PoisonError::into_inner);
    let served = Served {
        connection: connection.clone(),
        was_paired: false,
    };
    lock().insert(key, served);
    if let Err(error) = welcome(&connection).await {
        debug!(%error, "A device left at once");
        lock().remove(&key);
        return;
    }
    loop {
        let opened = if admits(peer) == Admit::Paired {
            if let Some(served) = lock().get_mut(&key) {
                served.was_paired = true;
            }
            guest = None;
            connection.accept_bi().await
        } else {
            match timeout(LOOKS_AGAIN, connection.accept_bi()).await {
                Ok(opened) => opened,
                Err(_)
                    if admits(peer) == Admit::No
                        || guest
                            .as_ref()
                            .is_some_and(|(_, until)| *until <= Instant::now()) =>
                {
                    connection.close(VarInt::from_u32(CLOSE_NOT_PAIRED), b"not paired");
                    break;
                }
                Err(_) => continue,
            }
        };
        let Ok((send, receive)) = opened else {
            break;
        };
        let arrived = Arrived {
            peer: Peer(peer),
            stream: tokio::io::join(receive, send),
            route: Route(connection.clone()),
        };
        if says.send(arrived).await.is_err() {
            warn!("Nobody takes the connections of devices any more");
            connection.close(VarInt::from_u32(CLOSE_BUSY), b"closing");
            break;
        }
    }
    lock().remove(&key);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks_of_containers_do_not_push_out_the_real_address()
    -> Result<(), std::net::AddrParseError> {
        let read = |all: &[&str]| {
            all.iter()
                .map(|at| at.parse())
                .collect::<Result<Vec<IpAddr>, _>>()
        };
        let mut all = read(&[
            "172.17.0.1",
            "172.18.0.1",
            "fd00::1",
            "169.254.1.1",
            "192.168.1.20",
            "10.8.0.2",
        ])?;
        let main = Some("10.8.0.2".parse()?);
        all.sort_by_key(|at| (rank(*at, main), *at));
        let sorted = read(&[
            "10.8.0.2",
            "192.168.1.20",
            "172.17.0.1",
            "172.18.0.1",
            "fd00::1",
            "169.254.1.1",
        ])?;
        assert_eq!(all, sorted);
        Ok(())
    }
}
