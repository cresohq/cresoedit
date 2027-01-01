//! A computer leaves the list: the user removed it here, or it ended the pairing itself.

use creso_chats_client::computers::{Address, ComputerStore, sign_out, take_ended};
use creso_chats_client::protocol::PhoneCommand;
use creso_kit::App;

use super::smart::{TOKENS, is_smart_allowed};
use super::{Computers, Copies, by_id, disconnect, load, saving, tell_manager};
use crate::phone;

/// Shows nothing of a computer any more.
pub(super) fn take_off(id: &str, cx: &mut App) {
    disconnect(id, cx);
    cx.default_global::<Computers>().forget(id);
    cx.default_global::<Copies>().0.remove(id);
}

/// The computer `id` ended the pairing, so the user need not remove it here as well.
pub(super) fn ended(id: &str, cx: &App) {
    let all = cx.try_global::<Computers>();
    let Some(pairings) = all.and_then(|all| all.pairings.get(id).copied()) else {
        return;
    };
    let id = id.to_owned();
    let taken = cx.background_executor().spawn({
        let id = id.clone();
        async move { take_ended(&ComputerStore::of_user()?, &id, pairings) }
    });
    cx.spawn(async move |cx| {
        let taken = taken.await;
        cx.update(|cx| match taken {
            Ok(Some(gone)) => {
                take_off(&id, cx);
                no_device(gone.host_id, false, cx);
            }
            // It was paired again meanwhile.
            Ok(None) => load(cx),
            Err(error) => tracing::error!(%error, "Could not save the list of computers"),
        });
    })
    .detach();
}

/// A computer that left the list is no paired device of this one either.
fn no_device(host_id: Option<String>, blocks: bool, cx: &mut App) {
    if let Some(host_id) = host_id {
        let command = PhoneCommand::RemoveComputer { host_id, blocks };
        phone::command(command, cx, |answer, _| {
            if let Err(error) = answer {
                tracing::warn!(?error, "Another computer may still be a paired device");
            }
        });
    } else {
        tell_manager(cx);
    }
}

/// Forgets a computer and signs out of it, if it can be reached. It cannot use this one any more.
pub fn remove(id: &str, cx: &mut App) {
    let Some(address) = by_id(id, cx).map(|computer| computer.address.clone()) else {
        return;
    };
    take_off(id, cx);
    let id = id.to_owned();
    let smart_allowed = is_smart_allowed(cx);
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let store = match ComputerStore::of_user() {
            Ok(store) => store,
            Err(error) => {
                tracing::error!(%error, "Could not sign out of a computer");
                return;
            }
        };
        let taken = background.spawn({
            let (store, id) = (store.clone(), id.clone());
            async move { saving::forget(&store, &id) }
        });
        let host_id = taken.await.unwrap_or_else(|error| {
            tracing::error!(%error, "Could not save the list of computers");
            None
        });
        // Before the other one is asked: that takes a while, and the user may pair it again meanwhile.
        cx.update(|cx| no_device(host_id, true, cx));
        let signs_out = background.spawn(async move {
            sign_out_of(&store, &id, &address, smart_allowed);
        });
        signs_out.await;
    })
    .detach();
}

/// Tells a removed computer that it is not used any more. Waits for the network.
fn sign_out_of(store: &ComputerStore, id: &str, address: &Address, smart_allowed: bool) {
    match store.token(id) {
        Ok(Some(token)) if token.is_smart() && !smart_allowed => {
            tracing::info!("Smart Connect is off, so the computer is not told that it was removed");
        }
        Ok(Some(token)) => drop(sign_out(address, &token)),
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "Could not read the token of a computer"),
    }
    if let Err(error) = TOKENS.write(id, TOKENS.next(), || store.forget_token(id)) {
        tracing::error!(%error, "Could not delete the token of a computer");
    }
}
