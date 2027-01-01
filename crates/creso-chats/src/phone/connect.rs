//! Automatic connections: another computer that a phone introduces to this one, and a phone that
//! wants to use the other computers this one knows.
//!
//! Nothing here looks for computers or repeats itself. An introduction whose computer does not
//! answer waits for an event: the server starts, that computer connects, or a phone introduces it
//! again.

use std::sync::Arc;

use creso_chats_client::computers::{
    ComputerStore, EndedBy, StoreFailure, Visitor, WaitingOffer, end_with, join, take_offer,
};
use creso_core::clock::unix_secs;
use creso_remote::{ConnectCall, ConnectError, KnownComputerDto, RemoteBridge, resolve_host_name};
use tokio::sync::Mutex;
use tracing::{info, warn};

use super::Phone;
use crate::context::Cx;

/// As long as a ticket for a computer lasts.
const WAITS_SECS: u64 = 7 * 24 * 60 * 60;

/// What this needs, while the Companion runs.
#[derive(Debug, Default)]
pub(super) struct Connections {
    /// The list of other computers. `None` before the Companion was on.
    store: Option<ComputerStore>,
    /// One introduction after the other, so that none is redeemed twice.
    one: Arc<Mutex<()>>,
    /// Counts the changes of the list.
    pub(super) changes: u64,
}

/// What an introduction needs away from the thread of the logic.
#[derive(Clone)]
struct Desk {
    store: ComputerStore,
    bridge: RemoteBridge,
    /// The user lets this computer use Smart Connect.
    smart: bool,
}

fn desk(cx: &Cx<'_>) -> Option<(Desk, Arc<Mutex<()>>)> {
    let phone = cx.try_global::<Phone>()?;
    let desk = Desk {
        store: phone.connections.store.clone()?,
        bridge: phone.bridge.clone()?,
        smart: cx
            .settings()
            .is_some_and(|settings| settings.remote.has_smart_connect()),
    };
    Some((desk, Arc::clone(&phone.connections.one)))
}

/// The server starts with this list of computers.
pub(super) fn use_store(store: ComputerStore, cx: &mut Cx<'_>) {
    cx.global_mut::<Phone>().connections.store = Some(store);
}

/// Does what a phone asks for.
pub(super) fn run(call: ConnectCall, cx: &Cx<'_>) {
    let call = match call {
        ConnectCall::Left { host_id } => return end(vec![host_id], EndedBy::Other, cx),
        call => call,
    };
    let Some((desk, one)) = desk(cx) else {
        match call {
            ConnectCall::Offer { reply, .. } => reply.respond(Err(ConnectError::NotSaved)),
            ConnectCall::Join { reply, .. } => reply.respond(Err(ConnectError::NotSaved)),
            ConnectCall::Left { .. } => {}
        }
        return;
    };
    let task = cx.spawn(async move |cx| {
        let background = cx.background_executor().clone();
        match call {
            ConnectCall::Offer {
                offer,
                scanned_at_secs,
                reply,
            } => {
                let waits = WaitingOffer {
                    until_secs: unix_secs().saturating_add(WAITS_SECS),
                    scanned_at_secs,
                    offer,
                };
                let turn = one.lock().await;
                let taken = background.spawn(async move { desk.take_new(&waits) }).await;
                drop(turn);
                if taken == Ok(true) {
                    cx.update(list_changed);
                }
                reply.respond(taken.map(|_| true));
            }
            ConnectCall::Join {
                client_id,
                paired_at_secs,
                host_id,
                reply,
            } => {
                let joined = background.spawn(async move {
                    join(
                        &desk.store,
                        &client_id,
                        paired_at_secs,
                        &host_id,
                        desk.smart,
                    )
                });
                let joined = joined.await;
                if joined == Err(ConnectError::Unknown) {
                    // It may have another ID now.
                    cx.update(list_changed);
                }
                reply.respond(joined);
            }
            ConnectCall::Left { .. } => {}
        }
    });
    task.detach();
}

/// The pairing with the computers `host_ids` ended, so they leave the list of other computers.
pub(super) fn end(host_ids: Vec<String>, by: EndedBy, cx: &Cx<'_>) {
    let Some((desk, one)) = desk(cx).filter(|_| !host_ids.is_empty()) else {
        return;
    };
    // Waiting for its turn takes a while, and the user may pair one of them again meanwhile.
    let ended_at = unix_secs();
    let task = cx.spawn(async move |cx| {
        let _turn = one.lock().await;
        let ended = cx.background_executor().spawn(async move {
            let mut changed = false;
            for host_id in host_ids {
                match end_with(&desk.store, &host_id, by, ended_at, desk.smart) {
                    Ok(ended) => changed |= ended,
                    Err(error) => warn!(%error, "Could not take a computer off the list"),
                }
            }
            changed
        });
        if ended.await {
            info!(?by, "The connection with another computer ended");
            cx.update(list_changed);
        }
    });
    task.detach();
}

/// Tries the introductions that wait: all of them, or those of the computer `host_id`. Without the
/// user's consent they end instead.
pub(super) fn try_waiting(host_id: Option<String>, cx: &Cx<'_>) {
    let Some((desk, one)) = desk(cx) else {
        return;
    };
    let task = cx.spawn(async move |cx| {
        let _turn = one.lock().await;
        let background = cx.background_executor().clone();
        let tried = background.spawn(async move { desk.try_waiting(host_id.as_deref()) });
        match tried.await {
            Ok(true) => cx.update(list_changed),
            Ok(false) => {}
            Err(error) => warn!(%error, "Could not read which computers wait for a connection"),
        }
    });
    task.detach();
}

fn list_changed(cx: &mut Cx<'_>) {
    cx.global_mut::<Phone>().connections.changes += 1;
    Phone::refresh_status(cx);
    read_list(cx);
}

/// Tells the phones which computers this one can bring them to. The editor changes the list too.
pub(super) fn read_list(cx: &Cx<'_>) {
    let Some((desk, _)) = desk(cx) else {
        return;
    };
    let read = cx.background_executor().spawn(async move {
        match desk.store.load() {
            Ok(saved) => {
                let known = saved.computers.into_iter();
                let known = known
                    .filter(|computer| computer.introduces)
                    .filter_map(|known| {
                        Some(KnownComputerDto {
                            host_id: known.host_id?,
                            name: known.name,
                        })
                    });
                desk.bridge.set_known_computers(known.collect());
            }
            Err(error) => warn!(%error, "Could not read the list of other computers"),
        }
    });
    read.detach();
}

impl Desk {
    fn take(&self, waits: &WaitingOffer) -> Result<bool, ConnectError> {
        if !self.bridge.connects_devices() {
            return Err(ConnectError::Off);
        }
        let visitor = Visitor {
            label: format!("CresoEdit – {}", resolve_host_name()),
            id: self.bridge.computer_id(),
        };
        let taken = take_offer(&self.store, &visitor, waits, self.smart, || {
            self.bridge.connects_devices()
        });
        match &taken {
            Ok(true) => info!("Connected with another computer of the user"),
            Ok(false) => {}
            Err(why) => info!(%why, "Not connected with another computer"),
        }
        taken
    }

    /// Takes an introduction a phone brings. It is kept first, because this program may end while
    /// the other computer does not answer.
    fn take_new(&self, waits: &WaitingOffer) -> Result<bool, ConnectError> {
        let not_saved = |error: StoreFailure| {
            warn!(%error, "Could not keep an introduction");
            ConnectError::NotSaved
        };
        let mut waiting = self.store.waiting().unwrap_or_else(|error| {
            warn!(%error, "Could not read which computers wait for a connection");
            Vec::new()
        });
        waiting.retain(|other| other.offer.host_id != waits.offer.host_id);
        waiting.push(waits.clone());
        self.store.keep_waiting(&waiting).map_err(not_saved)?;
        let taken = self.take(waits);
        if taken != Err(ConnectError::NotReachable) {
            waiting.pop();
            self.store.keep_waiting(&waiting).map_err(not_saved)?;
        }
        taken
    }

    /// Returns whether the list of computers changed.
    fn try_waiting(&self, host_id: Option<&str>) -> Result<bool, StoreFailure> {
        let before = self.store.waiting()?;
        let now = unix_secs();
        let mut changed = false;
        let mut waiting = before.clone();
        waiting.retain(|waits| {
            let is_meant = host_id.is_none_or(|host_id| host_id == waits.offer.host_id);
            if waits.until_secs <= now {
                return false;
            }
            if !is_meant {
                return true;
            }
            let taken = self.take(waits);
            changed |= taken == Ok(true);
            taken == Err(ConnectError::NotReachable)
        });
        if waiting != before {
            self.store.keep_waiting(&waiting)?;
        }
        Ok(changed)
    }
}
