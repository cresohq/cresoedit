//! The way a connection really takes.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use iroh::TransportAddr;
use iroh::endpoint::Connection;
use netwatch::interfaces::{IpNet, State};

use crate::relay::relay_name;

/// The way data takes at the moment, as far as it is known for sure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    /// Another computer in the same network.
    Lan,
    Tailscale,
    /// Straight to the other computer, through networks nobody knows: a VPN, or several networks at home.
    Direct,
    /// Straight to the other computer, over the internet.
    Internet,
    /// Encrypted through the relay with this name.
    Relay(String),
}

/// The way to `address`, when it is not behind a relay. Needs the networks this computer is in.
#[must_use]
pub fn classify_address(address: IpAddr, networks: &[(IpAddr, u8)]) -> Path {
    let address = address.to_canonical();
    if is_tailscale(address) {
        Path::Tailscale
    } else if address.is_loopback()
        || networks
            .iter()
            .any(|(net, bits)| contains(*net, *bits, address))
    {
        Path::Lan
    } else if is_private(address) {
        Path::Direct
    } else {
        Path::Internet
    }
}

/// An address that the internet does not know.
const fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_private() || address.is_link_local(),
        IpAddr::V6(address) => address.is_unique_local() || address.is_unicast_link_local(),
    }
}

/// The ranges Tailscale gives to its devices. It also uses them where the first one means something else, but a
/// computer there is never reached with such an address.
const fn is_tailscale(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [first, second, ..] = address.octets();
            first == 100 && second & 0xc0 == 64
        }
        IpAddr::V6(address) => {
            let [first, second, third, ..] = address.segments();
            first == 0xfd7a && second == 0x115c && third == 0xa1e0
        }
    }
}

fn contains(net: IpAddr, bits: u8, address: IpAddr) -> bool {
    match (net, address) {
        (IpAddr::V4(net), IpAddr::V4(address)) if (1..32).contains(&bits) => {
            let mask = Ipv4Addr::from_bits(u32::MAX << (32 - bits));
            net & mask == address & mask
        }
        (IpAddr::V6(net), IpAddr::V6(address)) if (1..128).contains(&bits) => {
            let mask = Ipv6Addr::from_bits(u128::MAX << (128 - bits));
            net & mask == address & mask
        }
        _ => false,
    }
}

/// The networks this computer is in now.
pub async fn networks() -> Vec<(IpAddr, u8)> {
    let state = State::new().await;
    let up = state
        .interfaces
        .values()
        .filter(|interface| interface.is_up());
    up.flat_map(|interface| interface.addrs().collect::<Vec<_>>())
        .map(|net| match net {
            IpNet::V4(net) => (IpAddr::V4(net.addr()), net.prefix_len()),
            IpNet::V6 { net, .. } => (IpAddr::V6(net.addr()), net.prefix_len()),
        })
        .collect()
}

/// `None` while no path is chosen.
fn chosen(connection: &Connection) -> Option<TransportAddr> {
    let paths = connection.paths();
    let chosen = paths.iter().find(iroh::endpoint::Path::is_selected);
    chosen.map(|path| path.remote_addr().clone())
}

/// `None` while no path is chosen.
pub(crate) async fn selected(connection: &Connection) -> Option<Path> {
    match chosen(connection)? {
        TransportAddr::Relay(url) => Some(Path::Relay(relay_name(&url))),
        TransportAddr::Ip(address) => Some(classify_address(address.ip(), &networks().await)),
        _ => None,
    }
}

/// The connection of a device, to ask which way it takes now.
#[derive(Debug, Clone)]
pub struct Route(pub(crate) Connection);

impl Route {
    /// Whether everything goes through the relay at the moment.
    #[must_use]
    pub fn is_relayed(&self) -> bool {
        matches!(chosen(&self.0), Some(TransportAddr::Relay(_)))
    }
}
