//! The WebSocket of another computer ([`COMPUTER_ROUTE`]). It only moves messages between the
//! computer and the chat logic, and ends with the device's pairing.

mod outlet;
#[cfg(test)]
mod tests;

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use axum::{Extension, Router};
use futures_util::future::{Fuse, FusedFuture as _};
use futures_util::{FutureExt as _, StreamExt};
use tokio::time::Instant;
use tracing::{debug, warn};

use super::session::extract_bearer_token;
use super::{
    AppRouterState, authenticate, forbidden_response, origin_allowed, unauthorized_response,
};
use crate::auth::AuthenticatedDevice;
use crate::computer::{
    COMPUTER_ROUTE, ComputerCaller, MOST_COMPUTER_BYTES, MOST_PART_BYTES, MessageParts,
    message_parts,
};
use crate::protocol::RemoteCommand;
use crate::ws::{ComputerGuard, close_revoked};
use outlet::Outlet;
pub(super) use outlet::Relayed;

const PING_INTERVAL: Duration = Duration::from_secs(10);
/// A computer that says nothing for this long, not even an answer to a ping, is gone.
const SILENCE_LIMIT: Duration = Duration::from_secs(35);

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new().route(COMPUTER_ROUTE, get(handle_computer))
}

async fn handle_computer(
    State(state): State<Arc<AppRouterState>>,
    relayed: Option<Extension<Relayed>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, state.public_origin.as_deref()) {
        warn!("Rejected a computer from a foreign Origin");
        return forbidden_response("Origin not allowed");
    }
    let Some(device) = authenticate(&state.bridge, &headers) else {
        let token = extract_bearer_token(&headers);
        if token.is_some_and(|token| state.bridge.was_ended(token)) {
            return StatusCode::GONE.into_response();
        }
        return unauthorized_response();
    };
    let relayed = relayed.map(|Extension(relayed)| relayed);
    ws.max_message_size(MOST_PART_BYTES)
        .max_frame_size(MOST_PART_BYTES)
        .on_upgrade(move |socket| run(socket, relayed, state, device))
}

async fn run(
    socket: WebSocket,
    relayed: Option<Relayed>,
    state: Arc<AppRouterState>,
    device: AuthenticatedDevice,
) {
    // When the logic or the line is behind, the other one waits instead of filling the memory.
    let (says, incoming) = async_channel::bounded(2);
    let (outgoing, hears) = async_channel::bounded(1);
    let caller = ComputerCaller {
        device_id: device.id.clone(),
        incoming,
        outgoing,
    };
    let _counted = ComputerGuard::new(&state.bridge);
    let opened = state
        .bridge
        .send_command(RemoteCommand::OpenComputer(caller));
    if let Err(err) = opened {
        warn!(%err, "Nobody is there for a computer");
        return;
    }
    debug!(device_id = %device.id, "A computer connected");
    serve(socket, relayed, &state, &device, &says, &hears).await;
    debug!(device_id = %device.id, "A computer disconnected");
}

async fn serve(
    socket: WebSocket,
    relayed: Option<Relayed>,
    state: &AppRouterState,
    device: &AuthenticatedDevice,
    says: &Sender<String>,
    hears: &Receiver<String>,
) {
    let (tx, mut rx) = socket.split();
    let mut outlet = Outlet::new(tx, relayed);
    let mut revoked = state.bridge.subscribe_revocations();
    // It may have been revoked since the token was checked.
    revoked.mark_changed();
    let mut ping = tokio::time::interval(PING_INTERVAL);
    let mut last_heard = Instant::now();
    let mut parts = MessageParts::new(MOST_COMPUTER_BYTES);
    // What goes out, so that nothing else waits for a long message.
    let mut leaving = Vec::new().into_iter();
    // What came in and waits until the logic takes it. Nothing else is read meanwhile.
    let mut passing = pin!(Fuse::<async_channel::Send<'_, String>>::terminated());
    loop {
        tokio::select! {
            biased;
            () = state.wait_for_shutdown() => break,
            changed = revoked.changed() => {
                if changed.is_err() || !state.bridge.is_device_paired(&device.id) {
                    close_revoked(outlet.sink(), &mut rx).await;
                    return;
                }
            }
            _ = ping.tick() => {
                let is_silent = passing.is_terminated() && last_heard.elapsed() > SILENCE_LIMIT;
                if is_silent || !outlet.ping().await {
                    return;
                }
            }
            passed = &mut passing, if !passing.is_terminated() => {
                last_heard = Instant::now();
                if passed.is_err() {
                    break;
                }
            }
            message = rx.next(), if passing.is_terminated() => {
                last_heard = Instant::now();
                match message {
                    Some(Ok(Message::Text(text))) => match parts.take(text.as_str()) {
                        Ok(None) => {}
                        Ok(Some(message)) => passing.set(says.send(message).fuse()),
                        Err(err) => {
                            warn!(%err, "Closing the connection of a computer");
                            break;
                        }
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    Some(Ok(Message::Binary(_) | Message::Close(_)) | Err(_)) | None => break,
                }
            }
            () = outlet::until(outlet.due()) => {
                if !outlet.flush().await {
                    return;
                }
            }
            part = next_part(&mut leaving, hears) => {
                let Some(part) = part else {
                    break;
                };
                if !outlet.add(part).await {
                    return;
                }
            }
        }
    }
    outlet.close().await;
}

/// The next part to send. `None` when nothing follows. Nothing is lost when it is not awaited to
/// its end.
async fn next_part(
    leaving: &mut std::vec::IntoIter<String>,
    hears: &Receiver<String>,
) -> Option<String> {
    if let Some(part) = leaving.next() {
        return Some(part);
    }
    let message = hears.recv().await.ok()?;
    *leaving = message_parts(&message).into_iter();
    leaving.next()
}
