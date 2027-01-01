//! The computers the user removed, which do not come back by themselves.

use std::collections::{BTreeMap, BTreeSet};

use creso_core::clock::unix_secs;
use serde::{Deserialize, Serialize};

use super::{Address, Saved, SavedComputer};

/// As long as a phone keeps an introduction. What comes later is from new codes, and the address
/// may belong to another computer by then.
const ADDRESS_COUNTS_SECS: u64 = 30 * 24 * 60 * 60;

/// Which computers the user removed.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removed {
    /// What they call themselves.
    #[serde(default)]
    ids: BTreeSet<String>,
    /// The addresses of those that never said it, and when they were removed in Unix time.
    #[serde(default)]
    addresses: BTreeMap<String, u64>,
}

impl Removed {
    pub(super) fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.addresses.is_empty()
    }

    /// Whether the user removed the computer that calls itself `host_id`.
    #[must_use]
    pub fn has(&self, host_id: &str) -> bool {
        self.ids.contains(host_id)
    }

    /// Whether a computer that never said what it calls itself was removed at one of `addresses`.
    pub(super) fn has_address(&self, addresses: &[Address]) -> bool {
        let now = unix_secs();
        addresses.iter().any(|address| {
            let removed = self.addresses.get(&address.to_string());
            removed.is_some_and(|at| now.saturating_sub(*at) < ADDRESS_COUNTS_SECS)
        })
    }
}

impl Saved {
    /// Takes the computer `id` off the list, and keeps it from coming back by itself.
    pub fn remove(&mut self, id: &str) -> Option<SavedComputer> {
        let at = self.computers.iter().position(|known| known.id == id)?;
        let gone = self.computers.remove(at);
        self.folds.remote.remove(id);
        if let Some(host_id) = &gone.host_id {
            self.removed.ids.insert(host_id.clone());
        } else {
            let address = gone.address.to_string();
            self.removed.addresses.insert(address, unix_secs());
        }
        Some(gone)
    }

    /// The computer removed at `address` calls itself `host_id`. The user may have added it again
    /// meanwhile.
    pub fn name_removed(&mut self, address: &Address, host_id: String) {
        self.removed.addresses.remove(&address.to_string());
        let is_back = |known: &SavedComputer| known.host_id.as_ref() == Some(&host_id);
        if !self.computers.iter().any(is_back) {
            self.removed.ids.insert(host_id);
        }
    }

    /// The user wants `computer`, whatever happened before.
    pub fn put(&mut self, computer: SavedComputer) {
        if let Some(host_id) = &computer.host_id {
            self.removed.ids.remove(host_id);
        }
        self.removed.addresses.remove(&computer.address.to_string());
        match self.computers.iter_mut().find(|it| it.id == computer.id) {
            Some(known) => *known = computer,
            None => self.computers.push(computer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computers::PairingLink;

    #[test]
    fn an_address_keeps_a_computer_away_only_for_a_while_and_until_its_name_is_known()
    -> Result<(), Box<dyn std::error::Error>> {
        let address = PairingLink::read("desk.local")?.address;
        let at = [address.clone()];
        let desk = SavedComputer::new("Desk".into(), address.clone(), &[]);
        let mut saved = Saved::default();
        saved.put(desk.clone());
        assert!(saved.remove(&desk.id).is_some());
        assert!(saved.removed.has_address(&at));

        let mut later = saved.clone();
        for removed_at in later.removed.addresses.values_mut() {
            *removed_at -= ADDRESS_COUNTS_SECS;
        }
        assert!(!later.removed.has_address(&at));

        let mut named = saved.clone();
        named.name_removed(&address, "d".into());
        assert!(named.removed.has("d") && !named.removed.has_address(&at));

        // Added again with a code before its name was known.
        saved.put(SavedComputer {
            host_id: Some("d".into()),
            ..desk
        });
        saved.name_removed(&address, "d".into());
        assert!(saved.removed.is_empty());
        Ok(())
    }
}
