//! The way a connection takes, and what keeps the connection of Smart Connect.

use async_channel::Sender;
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use super::{ComputerEvent, Runner};
#[cfg(feature = "smart-connect")]
use super::{End, Socket, Token, config, ended};

type ToAddress = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The way the data takes now. It is known only with Smart Connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    /// Straight to a computer in the same network.
    Lan,
    Tailscale,
    /// To the address the user entered, somewhere else.
    Address,
    /// Straight to the computer, through networks nobody knows, for example a VPN.
    Direct,
    /// Straight to the computer, encrypted, over the internet.
    Internet,
    /// Encrypted through the relay with this name.
    Relay(String),
}

/// What has to stay as long as the socket.
#[derive(Default)]
pub(super) struct Held {
    #[cfg(feature = "smart-connect")]
    line: Option<(creso_smart::Line, tokio::task::JoinSet<()>)>,
}

impl Held {
    /// Ends the connection below the socket.
    #[cfg_attr(
        not(feature = "smart-connect"),
        expect(clippy::unused_async, reason = "waits with Smart Connect")
    )]
    pub(super) async fn let_go(self) {
        #[cfg(feature = "smart-connect")]
        if let Some((line, tasks)) = self.line {
            drop(tasks);
            line.close().await;
        }
    }
}

/// Says which way a connection to an address takes, where that is known for sure.
#[cfg(feature = "smart-connect")]
pub(super) async fn tell_address(socket: &ToAddress, events: &Sender<ComputerEvent>) {
    let stream = match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => stream,
        MaybeTlsStream::Rustls(stream) => stream.get_ref().0,
        _ => return,
    };
    let Ok(peer) = stream.peer_addr() else {
        return;
    };
    let networks = creso_smart::networks().await;
    let path = match creso_smart::classify_address(peer.ip(), &networks) {
        // Something on this computer passes it on, for example a tunnel.
        _ if peer.ip().is_loopback() => Path::Address,
        creso_smart::Path::Lan => Path::Lan,
        creso_smart::Path::Tailscale => Path::Tailscale,
        _ => Path::Address,
    };
    // Nobody listens any more when the pairing ended.
    let _ = events.try_send(ComputerEvent::Path(Some(path)));
}

/// A build without the feature does not look.
#[cfg(not(feature = "smart-connect"))]
#[expect(clippy::unused_async, reason = "waits with Smart Connect")]
pub(super) async fn tell_address(_: &ToAddress, _: &Sender<ComputerEvent>) {}

impl Runner {
    pub(super) fn forget_path(&self) {
        if cfg!(feature = "smart-connect") {
            self.tell(ComputerEvent::Path(None));
        }
    }
}

/// A socket through Smart Connect, and the access for the next time when it is another one.
#[cfg(feature = "smart-connect")]
pub(super) async fn open_smart(
    access: &creso_smart::Access,
    request: tokio_tungstenite::tungstenite::http::Request<()>,
    events: Sender<ComputerEvent>,
) -> Result<(Socket, Held, Option<Token>), End> {
    let reach = access
        .reach()
        .map_err(|error| End::Lost(error.to_string()))?;
    let line = creso_smart::Line::open(&reach).await;
    let line = line.map_err(|error| line_ended(&error))?;
    let renewed = access.renewed(&line).await.map(Token::smart);
    let stream = line.stream().await.map_err(|error| line_ended(&error))?;
    let opened = tokio_tungstenite::client_async_with_config(request, stream, Some(config()));
    let (socket, _) = opened.await.map_err(|error| ended(&error))?;
    let mut path = line.path();
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(async move {
        loop {
            let now = path.borrow_and_update().clone().map(known);
            let told = events.try_send(ComputerEvent::Path(now));
            if told.is_err() || path.changed().await.is_err() {
                return;
            }
        }
    });
    let held = Held {
        line: Some((line, tasks)),
    };
    Ok((Box::new(socket), held, renewed))
}

#[cfg(feature = "smart-connect")]
fn known(path: creso_smart::Path) -> Path {
    match path {
        creso_smart::Path::Lan => Path::Lan,
        creso_smart::Path::Tailscale => Path::Tailscale,
        creso_smart::Path::Direct => Path::Direct,
        creso_smart::Path::Internet => Path::Internet,
        creso_smart::Path::Relay(name) => Path::Relay(name),
    }
}

#[cfg(feature = "smart-connect")]
fn line_ended(error: &creso_smart::LineError) -> End {
    match error {
        creso_smart::LineError::NotPaired => End::Revoked { certain: true },
        error => End::Lost(error.to_string()),
    }
}
