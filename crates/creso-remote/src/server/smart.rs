//! Smart Connect: the same server behind connections that are encrypted from device to device.
//!
//! Who connects has proved an identity. Without signing in there is only pairing, and a token counts
//! only together with the identity of the device it was given to. Nothing else of this computer or
//! its network can be reached.

use std::io;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::serve::{IncomingStream, Listener};
use axum::{Extension, Json, Router};
use creso_core::private_file;
use creso_smart::{
    Arrived, Host, HostOptions, RelayAddress, RelayState, Route, SecretKey, WAY_ROUTE, Way,
    read_key, write_key,
};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use super::computer::Relayed;
use super::session::{ProvenIdentity, extract_bearer_token};
use super::{not_found_response, unauthorized_response};
use crate::smart::{SmartRelay, SmartStatus};
use crate::state::RemoteBridge;

const KEY_FILE: &str = "identity.key";
/// All devices of Smart Connect together are one address for the limit of attempts to pair: an
/// identity costs nothing. The address leads nowhere.
const ADDRESS: IpAddr = IpAddr::V6(Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 1));

/// Starts Smart Connect for `router` when there is a `relay` in the settings, maybe an empty one.
/// Returns the router for the local network.
pub(super) fn start_beside(
    router: Router,
    relay: Option<String>,
    bridge: &RemoteBridge,
    shutdown: &watch::Receiver<bool>,
) -> (Router, Option<JoinHandle<()>>) {
    let local = without_proof(router.clone(), bridge);
    let started =
        relay.map(|relay| tokio::spawn(run(relay, router, bridge.clone(), shutdown.clone())));
    (local, started)
}

/// Serves `router` to devices anywhere until `shutdown`. The server in the local network does not
/// depend on it.
async fn run(relay: String, router: Router, bridge: RemoteBridge, shutdown: watch::Receiver<bool>) {
    let mut ends = shutdown.clone();
    let serving = async {
        serve(relay, router, &bridge, shutdown).await;
        // It stays visible why it does not run.
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = serving => {}
        _ = ends.wait_for(|&stopped| stopped) => {}
    }
    let host = bridge.smart_host();
    bridge.set_smart_host(None);
    bridge.set_smart_status(None);
    if let Some(host) = host {
        host.end().await;
    }
}

async fn serve(
    relay: String,
    router: Router,
    bridge: &RemoteBridge,
    shutdown: watch::Receiver<bool>,
) {
    let folder = bridge.smart_folder();
    let key = tokio::task::spawn_blocking(move || own_key(&folder)).await;
    let key = match key.map_err(io::Error::other).flatten() {
        Ok(key) => key,
        Err(error) => {
            warn!(%error, "Smart Connect has no identity for this computer");
            return tell(bridge, String::new(), SmartRelay::Failed(error.to_string()));
        }
    };
    let computer = key.public().to_string();
    let Ok(relay) = RelayAddress::read(&relay) else {
        return tell(bridge, computer, SmartRelay::Invalid);
    };
    tell(bridge, computer.clone(), SmartRelay::Connecting);
    let options = HostOptions { secret: key, relay };
    let asked = bridge.clone();
    let started = Host::start(options, move |peer| asked.admit(&peer.to_string())).await;
    let (host, arrived) = match started {
        Ok(started) => started,
        Err(error) => {
            warn!(%error, "Smart Connect does not start");
            return tell(bridge, computer, SmartRelay::Failed(error.to_string()));
        }
    };
    let host = Arc::new(host);
    bridge.set_smart_host(Some(Arc::clone(&host)));
    info!("Smart Connect started");
    let router = with_gate(router, bridge);
    let listener = Arriving(arrived);
    let server = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<PeerInfo>(),
    );
    let mut stops = shutdown;
    let server = server.with_graceful_shutdown(async move {
        let _ = stops.wait_for(|&stopped| stopped).await;
    });
    tokio::select! {
        ended = async { server.await } => if let Err(error) = ended {
            warn!(%error, "Smart Connect ended");
        },
        () = follow_relay(&host, bridge, &computer) => {}
        () = end_revoked(&host, bridge) => {}
    }
}

fn tell(bridge: &RemoteBridge, computer: String, relay: SmartRelay) {
    bridge.set_smart_status(Some(SmartStatus { computer, relay }));
}

/// The identity of this computer, made with the first start. Blocks.
fn own_key(folder: &std::path::Path) -> io::Result<SecretKey> {
    if let Some(text) = private_file::read(&folder.join(KEY_FILE))? {
        // A new one would silently lock out every device.
        return read_key(&text).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the file with the identity is damaged",
            )
        });
    }
    let key = SecretKey::generate();
    private_file::write(folder, KEY_FILE, write_key(&key).as_bytes())?;
    Ok(key)
}

async fn follow_relay(host: &Host, bridge: &RemoteBridge, computer: &str) {
    let mut state = host.relay_state();
    loop {
        let now = *state.borrow_and_update();
        let relay = match now {
            RelayState::Connecting => SmartRelay::Connecting,
            RelayState::Connected => SmartRelay::Connected,
            RelayState::NotReachable => SmartRelay::NotReachable,
        };
        tell(bridge, computer.to_owned(), relay);
        if state.changed().await.is_err() {
            return;
        }
    }
}

async fn end_revoked(host: &Host, bridge: &RemoteBridge) {
    let mut revoked = bridge.subscribe_revocations();
    while revoked.changed().await.is_ok() {
        host.end_others(|peer| bridge.admit(&peer.to_string()));
    }
}

/// The connections of devices as a listener.
struct Arriving(mpsc::Receiver<Arrived>);

impl Listener for Arriving {
    type Io = creso_smart::Stream;
    type Addr = PeerInfo;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.0.recv().await {
            Some(arrived) => {
                let peer = PeerInfo {
                    identity: arrived.peer.0.to_string(),
                    route: arrived.route,
                };
                (arrived.stream, peer)
            }
            // The host is gone, and the server is about to be.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The identity the other side proved, and the way to it.
#[derive(Debug, Clone)]
struct PeerInfo {
    identity: String,
    route: Route,
}

impl Connected<IncomingStream<'_, Arriving>> for PeerInfo {
    fn connect_info(stream: IncomingStream<'_, Arriving>) -> Self {
        stream.remote_addr().clone()
    }
}

/// For connections where nobody proves an identity: a token that was given to one is worth nothing
/// there.
fn without_proof(router: Router, bridge: &RemoteBridge) -> Router {
    router.layer(axum::middleware::from_fn_with_state(
        bridge.clone(),
        refuse_unproven,
    ))
}

async fn refuse_unproven(
    State(bridge): State<RemoteBridge>,
    request: Request,
    next: Next,
) -> Response {
    let token = extract_bearer_token(request.headers());
    if token.is_some_and(|token| bridge.needs_proof(token)) {
        return unauthorized_response();
    }
    next.run(request).await
}

fn with_gate(router: Router, bridge: &RemoteBridge) -> Router {
    Router::new()
        .route(WAY_ROUTE, get(handle_way))
        .with_state(bridge.clone())
        .fallback_service(router)
        .layer(axum::middleware::from_fn_with_state(bridge.clone(), gate))
}

/// Everything passes here first.
async fn gate(
    State(bridge): State<RemoteBridge>,
    ConnectInfo(PeerInfo { identity, route }): ConnectInfo<PeerInfo>,
    mut request: Request,
    next: Next,
) -> Response {
    let pairs = request.method() == Method::POST && request.uri().path() == "/api/v1/pair";
    if !pairs {
        let token = extract_bearer_token(request.headers());
        if !token.is_some_and(|token| bridge.has_identity(token, &identity)) {
            return unauthorized_response();
        }
    }
    let from = ConnectInfo(SocketAddr::new(ADDRESS, 0));
    request.extensions_mut().insert(from);
    request.extensions_mut().insert(ProvenIdentity(identity));
    let relayed = Relayed(Arc::new(move || route.is_relayed()));
    request.extensions_mut().insert(relayed);
    next.run(request).await
}

/// How this computer is reached from now on, for the device that asks.
async fn handle_way(
    State(bridge): State<RemoteBridge>,
    Extension(ProvenIdentity(identity)): Extension<ProvenIdentity>,
) -> Response {
    let (Some(host), Ok(device)) = (bridge.smart_host(), identity.parse()) else {
        return not_found_response("Smart Connect is off");
    };
    let way = Way {
        relay: host.relay().to_string(),
        ticket: host.ticket_for(device).expose(),
        addresses: host.addresses(),
    };
    Json(way).into_response()
}
