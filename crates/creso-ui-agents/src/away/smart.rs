//! Smart Connect: whether it is used, and the ways to the computers that were paired
//! with an invitation.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use creso_chats_client::computers::{ComputerState, ComputerStore, Path, SavedComputer, Token};
use creso_kit::{App, Global};

use super::{Computer, Computers, Lines, by_id, computers, disconnect, enlist, set_state};

/// Whether the user lets this computer use Smart Connect.
#[derive(Default)]
struct SmartAllowed(bool);

impl Global for SmartAllowed {}

pub(super) fn is_smart_allowed(cx: &App) -> bool {
    cx.try_global::<SmartAllowed>()
        .is_some_and(|allowed| allowed.0)
}

/// Signing out with a token of Smart Connect asks the relay too.
pub(super) fn may_sign_out(token: &Token, cx: &App) -> bool {
    !token.is_smart() || is_smart_allowed(cx)
}

/// Follows the setting for Smart Connect. Without it, nothing is asked of a relay, and computers that
/// were paired with an invitation are not reached.
pub fn allow_smart(allowed: bool, cx: &mut App) {
    if is_smart_allowed(cx) == allowed {
        return;
    }
    cx.set_global(SmartAllowed(allowed));
    let smart = computers(cx)
        .iter()
        .filter(|computer| computer.address.is_smart());
    let smart: Vec<SavedComputer> = smart.map(|computer| saved(computer, cx)).collect();
    for computer in smart {
        if allowed {
            reconnect(computer, cx);
        } else {
            disconnect(&computer.id, cx);
            set_path(&computer.id, None, cx);
            set_state(&computer.id, ComputerState::SmartOff, cx);
        }
    }
}

/// What connecting needs of a computer. This is not for the list on the disk.
fn saved(computer: &Computer, cx: &App) -> SavedComputer {
    let all = cx.try_global::<Computers>();
    let pairings = all.and_then(|all| all.pairings.get(&computer.id).copied());
    SavedComputer {
        id: computer.id.clone(),
        name: computer.name.clone(),
        address: computer.address.clone(),
        host_id: None,
        introduces: false,
        pairings: pairings.unwrap_or_default(),
        paired_at_secs: 0,
    }
}

/// Connects to a computer whose token is on the disk.
fn reconnect(computer: SavedComputer, cx: &App) {
    let id = computer.id.clone();
    let read = cx.background_executor().spawn(async move {
        let token = ComputerStore::of_user().ok()?.token(&id);
        let token = token.inspect_err(|error| {
            tracing::warn!(%error, "Could not read the token of a computer");
        });
        token.ok().flatten()
    });
    cx.spawn(async move |cx| {
        let token = read.await;
        cx.update(|cx| {
            // It may be gone or connected again by now.
            let waits =
                by_id(&computer.id, cx).is_some_and(|known| known.state == ComputerState::SmartOff);
            if waits {
                enlist(computer, token, cx);
            }
        });
    })
    .detach();
}

/// Sends everything to the computer `id` through the relay, or lets it take the best way again. Only
/// for tests of the relay.
pub fn use_only_relay(id: &str, only_relay: bool, cx: &mut App) {
    let Some(line) = cx.default_global::<Lines>().0.get_mut(id) else {
        return;
    };
    line.token = line.token.clone().with_only_relay(only_relay);
    let token = line.token.clone();
    line.says.goes_with(token.clone());
    let computers = &mut cx.global_mut::<Computers>().list;
    if let Some(computer) = computers.iter_mut().find(|computer| computer.id == id) {
        computer.only_relay = Some(only_relay);
        computer.path = None;
    }
    keep_soon(id, token, cx);
}

/// The computer is reached in another way from now on.
pub(super) fn keep_soon(id: &str, token: Token, cx: &App) {
    let (id, order) = (id.to_owned(), TOKENS.next());
    let keeps = cx.background_executor().spawn(async move {
        let kept = ComputerStore::of_user().map_err(std::io::Error::other);
        let kept =
            kept.and_then(|store| TOKENS.write(&id, order, || store.keep_token(&id, &token)));
        if let Err(error) = kept {
            tracing::error!(%error, "Could not save how a computer is reached");
        }
    });
    keeps.detach();
}

pub(super) fn set_path(id: &str, path: Option<Path>, cx: &mut App) {
    if by_id(id, cx).is_some_and(|computer| computer.path != path) {
        let computers = &mut cx.global_mut::<Computers>().list;
        if let Some(computer) = computers.iter_mut().find(|computer| computer.id == id) {
            computer.path = path;
        }
    }
}

/// The order in which tokens are written. An older way to a computer must not replace a newer one, or come back
/// after the computer was removed.
pub(super) struct TokenSaves {
    next: AtomicU64,
    written: Mutex<BTreeMap<String, u64>>,
}

pub(super) static TOKENS: TokenSaves = TokenSaves {
    next: AtomicU64::new(1),
    written: Mutex::new(BTreeMap::new()),
};

impl TokenSaves {
    pub(super) fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub(super) fn write(
        &self,
        id: &str,
        order: u64,
        write: impl FnOnce() -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        let last = written.entry(id.to_owned()).or_default();
        if order > *last {
            write()?;
            *last = order;
        }
        drop(written);
        Ok(())
    }
}
