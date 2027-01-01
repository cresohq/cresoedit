//! Saving what this editor changes about the list of computers. The chat manager adds computers to
//! the same file, so each change is made to the list as it is on the disk, never to a copy.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use creso_chats_client::computers::{
    Address, Admission, ComputerStore, Folds, Saved, SavedComputer, StoreFailure, Token,
    host_id_at, sign_out,
};

use super::AddError;

/// A computer that gave this one a token.
pub(super) struct Paired {
    pub store: ComputerStore,
    pub computer: SavedComputer,
    pub token: Token,
    /// Where it was reached before it was paired again.
    pub before: Address,
}

/// The entry of the list for the computer at `address` that let this one in. What it calls itself
/// decides: another computer may have its old address now, and two may have the same name. `again`
/// is the one the user pairs again.
pub(super) fn entry(
    saved: &Saved,
    again: Option<&str>,
    address: &Address,
    admission: &Admission,
) -> SavedComputer {
    let list = &saved.computers;
    let told = admission.host_id.as_ref();
    let known = list
        .iter()
        .find(|known| told.is_some() && known.host_id.as_ref() == told)
        .or_else(|| list.iter().find(|known| again == Some(known.id.as_str())))
        .or_else(|| {
            list.iter().find(|known| {
                known.address == *address && (known.host_id.is_none() || told.is_none())
            })
        });
    let mut computer = known
        .cloned()
        .unwrap_or_else(|| SavedComputer::new(address.host(), address.clone(), list));
    computer.address = address.clone();
    computer.host_id.clone_from(&admission.host_id);
    computer.introduces = admission.introduces;
    computer.pairings = computer.pairings.wrapping_add(1);
    computer
}

/// Keeps the token and the computer. Returns the token the computer had before, which nobody needs
/// any more. When something fails, everything is as before.
pub(super) fn keep(paired: &Paired) -> Result<Option<Token>, AddError> {
    let not_saved = |error: &dyn std::fmt::Display| AddError::NotSaved(error.to_string());
    let (store, id) = (&paired.store, &paired.computer.id);
    let old = store.token(id).unwrap_or_else(|error| {
        tracing::warn!(%error, "Could not read the token of a computer");
        None
    });
    let kept = store.keep_token(id, &paired.token);
    let kept = kept.map_err(|error| not_saved(&error));
    let saved = kept.and_then(|()| {
        let saved = store.change(|saved| {
            // The user wants it again.
            if let Some(host_id) = &paired.computer.host_id {
                saved.removed.remove(host_id);
            }
            saved.removed.remove(&paired.computer.address.to_string());
            match saved.computers.iter_mut().find(|known| known.id == *id) {
                Some(known) => known.clone_from(&paired.computer),
                None => saved.computers.push(paired.computer.clone()),
            }
        });
        saved.map_err(|error| not_saved(&error))
    });
    let Err(error) = saved else {
        return Ok(old);
    };
    let back = old
        .as_ref()
        .map_or_else(|| store.forget_token(id), |old| store.keep_token(id, old));
    if let Err(error) = back {
        tracing::error!(%error, "Could not put back the token of a computer");
    }
    // Nobody has the token now, so the other computer should not list it either.
    let _ = sign_out(&paired.computer.address, &paired.token);
    Err(error)
}

/// Takes a computer off the list. It does not come back by itself, only when the user pairs with
/// it again.
pub(super) fn forget(store: &ComputerStore, id: &str) -> Result<(), StoreFailure> {
    let token = store.token(id).ok().flatten();
    let mut unnamed = None;
    store.change(|saved| {
        let gone = saved.computers.extract_if(.., |known| known.id == id);
        for known in gone.collect::<Vec<_>>() {
            // One that an older version added never said what it calls itself.
            let host_id = known.host_id.unwrap_or_else(|| {
                let address = known.address.to_string();
                unnamed = Some(known.address);
                address
            });
            saved.removed.insert(host_id);
        }
        saved.folds.remote.remove(id);
    })?;
    // It may be reached under other addresses, too. This comes last, because it takes a while.
    if let Some((address, token)) = unnamed.zip(token)
        && let Some(host_id) = host_id_at(&address, &token)
    {
        store.change(|saved| {
            saved.removed.insert(host_id);
        })?;
    }
    Ok(())
}

/// What the user chose about the computers and the list.
#[derive(Debug, Clone, Default)]
pub(super) struct Looks {
    /// The ids and what the user calls them.
    pub names: Vec<(String, String)>,
    pub folds: Folds,
}

/// Writes the looks one after the other, and never older ones over newer ones.
pub(super) struct Saves {
    next: AtomicU64,
    /// The number of the newest ones on the disk.
    written: Mutex<u64>,
}

pub(super) static SAVES: Saves = Saves::new();

impl Saves {
    pub(super) const fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
            written: Mutex::new(0),
        }
    }

    /// The place of looks in the order in which they were made.
    pub(super) fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub(super) fn write(
        &self,
        store: &ComputerStore,
        looks: &Looks,
        order: u64,
    ) -> Result<(), StoreFailure> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if order > *written {
            store.change(|saved| {
                for known in &mut saved.computers {
                    let named = looks.names.iter().find(|(id, _)| *id == known.id);
                    if let Some((_, name)) = named {
                        known.name.clone_from(name);
                    }
                }
                saved.folds.clone_from(&looks.folds);
            })?;
            *written = order;
        }
        drop(written);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
