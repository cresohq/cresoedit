//! The relay: its address, and how often it is tried.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use iroh::endpoint::{Builder, NetReportConfig, QuicTransportConfig, VarInt, presets};
use iroh::{
    Endpoint, RelayConfig, RelayMap, RelayMode, RelayProtocolVersion, RelayUrl, Watcher as _,
};
use tokio::sync::watch;
use tokio::time::Instant;
use tracing::{debug, info};

use crate::Ticket;

/// How the relay is for this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayState {
    Connecting,
    Connected,
    /// It does not answer, or refuses. It is tried again later.
    NotReachable,
}

/// The address of a relay: `https://`, a host, and nothing that could hold a secret.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RelayAddress(RelayUrl);

/// This is no address of a relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a relay has an address like https://relay.example.com")]
pub struct RelayError;

impl RelayAddress {
    /// A relay on this computer, for tests, may do without encryption.
    ///
    /// # Errors
    /// When it is no such address.
    pub fn read(text: &str) -> Result<Self, RelayError> {
        let text = text.trim();
        let url: RelayUrl = text.parse().map_err(|_| RelayError)?;
        let host = url.host_str().unwrap_or_default();
        let is_here = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
        let is_allowed = match url.scheme() {
            "https" => !host.is_empty(),
            "http" => is_here,
            _ => false,
        };
        let is_plain = url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path() == "/";
        // It has a byte for its length in an invitation.
        let is_short = url.as_str().len() < 200;
        (is_allowed && is_plain && is_short)
            .then_some(Self(url))
            .ok_or(RelayError)
    }

    /// What the user sees.
    #[must_use]
    pub fn name(&self) -> String {
        relay_name(&self.0)
    }

    /// Whether it runs on this computer, which only tests do.
    pub(crate) fn is_here(&self) -> bool {
        self.0.scheme() == "http"
    }

    pub(crate) const fn url(&self) -> &RelayUrl {
        &self.0
    }
}

impl fmt::Display for RelayAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.as_str().trim_end_matches('/'))
    }
}

pub(crate) fn relay_name(url: &RelayUrl) -> String {
    url.host_str().unwrap_or_default().to_owned()
}

/// An endpoint that uses `relay` and no other service. Without UDP it has no way but the relay.
pub(crate) fn builder(relay: Option<(&RelayAddress, &Ticket)>, udp: bool) -> Builder {
    let transport = QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(VarInt::from_u32(64))
        // The computer says with it that it lets the device in.
        .max_concurrent_uni_streams(VarInt::from_u32(1))
        .build();
    let mut net_report = NetReportConfig::minimal();
    // The only way to find out that the relay is there, because it has no UDP.
    net_report.https_probes = relay.is_some();
    let builder = Endpoint::builder(presets::Minimal)
        .clear_address_lookup()
        .transport_config(transport)
        .net_report_config(net_report)
        // Before it, a relay could replay a sign-in at another one.
        .min_relay_protocol_version(RelayProtocolVersion::V3)
        .relay_mode(relay.map_or(RelayMode::Disabled, |(relay, ticket)| {
            RelayMode::Custom(RelayMap::from(config(relay, ticket)))
        }));
    if udp {
        builder
    } else {
        builder.clear_ip_transports()
    }
}

fn config(relay: &RelayAddress, ticket: &Ticket) -> RelayConfig {
    RelayConfig::new(relay.0.clone(), None).with_auth_token(ticket.expose())
}

/// A relay that does not answer is left alone after this long.
const GIVES_UP: Duration = Duration::from_mins(1);
/// The pauses after that; the last one stays.
const PAUSES: [Duration; 4] = [
    Duration::from_mins(1),
    Duration::from_mins(5),
    Duration::from_mins(15),
    Duration::from_mins(60),
];

/// iroh tries a relay four times a minute for ever. One whose week is over, or whose account has no requests left,
/// must not hear from every device all day, so this takes it away for a while. Another network is a new chance.
/// `ticket` makes one for each attempt.
pub(crate) async fn keep_relay(
    endpoint: Endpoint,
    relay: RelayAddress,
    ticket: impl Fn() -> Ticket + Send,
    says: watch::Sender<RelayState>,
) {
    let say = |now: RelayState| {
        says.send_if_modified(|state| std::mem::replace(state, now) != now);
    };
    let mut status = endpoint.home_relay_status();
    let mut addresses = endpoint.watch_addr();
    let mut failed = 0_usize;
    loop {
        // While it works, nothing happens here.
        let mut lost: Option<Instant> = None;
        loop {
            let connected = status
                .get()
                .iter()
                .any(iroh::endpoint::RelayStatus::is_connected);
            if connected {
                failed = 0;
                lost = None;
                say(RelayState::Connected);
            } else {
                lost = lost.or_else(|| Some(Instant::now()));
                say(RelayState::Connecting);
            }
            let until = lost.map(|lost| lost + GIVES_UP);
            tokio::select! {
                changed = status.updated() => if changed.is_err() { return },
                () = sleep_until(until) => break,
            }
        }
        let pause = PAUSES
            .get(failed)
            .or(PAUSES.last())
            .copied()
            .unwrap_or(GIVES_UP);
        failed = failed.saturating_add(1);
        info!(relay = relay.name(), ?pause, "The relay does not answer");
        say(RelayState::NotReachable);
        endpoint.remove_relay(relay.url()).await;
        let before = direct(&endpoint);
        let end = Instant::now() + pause;
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(end) => break,
                changed = addresses.updated() => {
                    if changed.is_err() {
                        return;
                    }
                    if direct(&endpoint) != before {
                        debug!("Another network: the relay may answer there");
                        break;
                    }
                }
            }
        }
        let config = Arc::new(config(&relay, &ticket()));
        endpoint.insert_relay(relay.url().clone(), config).await;
    }
}

fn direct(endpoint: &Endpoint) -> Vec<std::net::IpAddr> {
    let mut addresses: Vec<_> = endpoint
        .addr()
        .ip_addrs()
        .map(std::net::SocketAddr::ip)
        .collect();
    addresses.sort_unstable();
    addresses.dedup();
    addresses
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
