//! The end of a pairing. Two computers are in each other's list, and each one is also a paired
//! device of the other. When the user removes one of the two, nothing of them stays anywhere.

use tracing::warn;

use super::{ComputerStore, SavedComputer, StoreFailure, sign_out};

/// Who ended it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndedBy {
    /// The user of this computer. The other one does not come back by itself.
    User,
    /// The other computer.
    Other,
}

/// Takes the computer that calls itself `host_id` off the list and signs out of it.
///
/// One that was paired again after `ended_at`, in Unix time, stays. Without `smart` nothing is asked
/// of a relay. Waits for the network. Returns whether the list changed.
///
/// # Errors
/// When the list cannot be used.
pub fn end_with(
    store: &ComputerStore,
    host_id: &str,
    by: EndedBy,
    ended_at: u64,
    smart: bool,
) -> Result<bool, StoreFailure> {
    if by == EndedBy::User {
        let mut waiting = store.waiting()?;
        let before = waiting.len();
        waiting.retain(|waits| waits.offer.host_id != host_id);
        if waiting.len() != before {
            store.keep_waiting(&waiting)?;
        }
    }
    let mut gone = Vec::new();
    store.change(|saved| {
        let known = saved.computers.iter();
        let known = known.filter(|known| known.host_id.as_deref() == Some(host_id));
        let (newer, known): (Vec<_>, Vec<_>) =
            known.partition(|known| known.paired_at_secs > ended_at);
        // It may be a paired device only, and still be introduced again.
        let stays_away = by == EndedBy::User && newer.is_empty();
        let known = known.into_iter();
        let ids: Vec<_> = known.map(|known| known.id.clone()).collect();
        gone = ids
            .iter()
            .filter_map(|id| match by {
                EndedBy::User => saved.remove(id),
                EndedBy::Other => saved.take(id),
            })
            .collect();
        if stays_away {
            saved.removed.add(host_id.to_owned());
        }
    })?;
    for computer in &gone {
        match store.token(&computer.id) {
            Ok(Some(token)) if !token.is_smart() || smart => {
                let _ = sign_out(&computer.address, &token);
            }
            Ok(_) => {}
            Err(error) => warn!(%error, "Could not read the token of a computer"),
        }
        forget_token(store, &computer.id);
    }
    Ok(!gone.is_empty())
}

/// The computer `id` ended the pairing number `pairings`. Takes it off the list, unless it was
/// paired again meanwhile.
///
/// # Errors
/// When the list cannot be used.
pub fn take_ended(
    store: &ComputerStore,
    id: &str,
    pairings: u32,
) -> Result<Option<SavedComputer>, StoreFailure> {
    let mut gone = None;
    store.change(|saved| {
        let mut list = saved.computers.iter();
        if list.any(|known| known.id == id && known.pairings == pairings) {
            gone = saved.take(id);
        }
    })?;
    if gone.is_some() {
        forget_token(store, id);
    }
    Ok(gone)
}

fn forget_token(store: &ComputerStore, id: &str) {
    if let Err(error) = store.forget_token(id) {
        warn!(%error, "Could not delete the token of a computer");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computers::PairingLink;

    #[test]
    fn a_computer_paired_again_stays_and_one_that_is_not_listed_is_kept_away()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let store = ComputerStore::new(folder.path().join("computers.json"), folder.path());
        let address = PairingLink::read("desk.local")?.address;
        let desk = SavedComputer {
            host_id: Some("d".into()),
            paired_at_secs: 11,
            ..SavedComputer::new("Desk".into(), address, &[])
        };
        store.change(|saved| saved.put(desk.clone()))?;

        // The user removed it, and paired it again before its turn came.
        assert!(!end_with(&store, "d", EndedBy::User, 10, false)?);
        let saved = store.load()?;
        assert_eq!(saved.computers, [desk]);
        assert!(!saved.removed.has("d"));
        assert!(end_with(&store, "d", EndedBy::User, 11, false)?);
        assert!(store.load()?.removed.has("d"));

        // It was a paired device only.
        assert!(!end_with(&store, "other", EndedBy::Other, 11, false)?);
        assert!(!store.load()?.removed.has("other"));
        assert!(!end_with(&store, "other", EndedBy::User, 11, false)?);
        assert!(store.load()?.removed.keeps_away("other", 0));
        Ok(())
    }
}
