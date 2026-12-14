//! The tiles of one canvas tab, without GPUI: which are cached, requested or stale, a memory
//! budget, and dropping answers for an older revision or zoom.
//!
//! Memory budget: [`BUDGET_BYTES`] of decoded pixels per tab (64 tiles of 512 × 512), raised to
//! twice the tiles on screen for windows with more device pixels than that covers. The least
//! recently drawn tiles go first.

use std::collections::{HashMap, HashSet};

use super::layout::TileKey;

/// Decoded pixels a tab keeps.
pub(crate) const BUDGET_BYTES: usize = 64 * 1024 * 1024;
/// Tile requests one tab has on their way at once.
pub(crate) const MAX_IN_FLIGHT: usize = 4;

#[derive(Debug)]
struct Entry<I> {
    image: I,
    bytes: usize,
    /// Changed since it was drawn; shown until the new tile arrives.
    stale: bool,
    /// Last time it was drawn, for eviction.
    used: u64,
}

/// What a request was made for; its answer counts only while both still hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ticket {
    pub(crate) key: TileKey,
    pub(crate) revision: u64,
}

#[derive(Debug)]
pub(crate) struct TileCache<I> {
    /// Bumped whenever cached or requested pixels may be out of date.
    revision: u64,
    /// The scale tiles are drawn at now.
    scale_milli: u32,
    entries: HashMap<TileKey, Entry<I>>,
    requested: HashSet<TileKey>,
    /// Tiles whose request failed at this revision and scale; not asked for again until
    /// something changes, so a broken extension is not asked in a loop.
    failed: HashSet<TileKey>,
    /// Requests on their way, including ones whose answer will be dropped.
    in_flight: usize,
    bytes: usize,
    budget: usize,
    clock: u64,
}

impl<I: Clone> Default for TileCache<I> {
    fn default() -> Self {
        Self::with_budget(BUDGET_BYTES)
    }
}

impl<I: Clone> TileCache<I> {
    pub(crate) fn with_budget(budget: usize) -> Self {
        Self {
            revision: 0,
            scale_milli: 0,
            entries: HashMap::new(),
            requested: HashSet::new(),
            failed: HashSet::new(),
            in_flight: 0,
            bytes: 0,
            budget,
            clock: 0,
        }
    }

    /// The tile's image to draw (also while stale), and marks it as used.
    pub(crate) fn draw(&mut self, key: &TileKey) -> Option<I> {
        self.clock += 1;
        let entry = self.entries.get_mut(key)?;
        entry.used = self.clock;
        Some(entry.image.clone())
    }

    /// Raises the budget to at least `bytes` (never below [`BUDGET_BYTES`] for the default).
    pub(crate) fn ensure_budget(&mut self, bytes: usize) {
        self.budget = self.budget.max(bytes);
    }

    /// Tiles at most this many bytes each fit the budget this many times.
    pub(crate) const fn capacity(&self, tile_bytes: usize) -> usize {
        self.budget / if tile_bytes == 0 { 1 } else { tile_bytes }
    }

    /// Which of `wanted` (in priority order) to request now: missing or stale, not on their way,
    /// and no more than the free request slots. Marks them requested.
    pub(crate) fn take_requests(&mut self, wanted: &[TileKey]) -> Vec<Ticket> {
        let free = MAX_IN_FLIGHT.saturating_sub(self.in_flight);
        let picked: Vec<TileKey> = wanted
            .iter()
            .filter(|key| key.scale_milli == self.scale_milli)
            .filter(|key| !self.requested.contains(key) && !self.failed.contains(key))
            .filter(|key| self.entries.get(key).is_none_or(|entry| entry.stale))
            .take(free)
            .copied()
            .collect();
        self.in_flight += picked.len();
        self.requested.extend(picked.iter().copied());
        picked
            .into_iter()
            .map(|key| Ticket {
                key,
                revision: self.revision,
            })
            .collect()
    }

    /// Stores an answer. Returns whether it was taken (not stale) and the images evicted to
    /// stay within the budget, which the caller frees.
    pub(crate) fn insert(&mut self, ticket: Ticket, image: I, bytes: usize) -> (bool, Vec<I>) {
        self.in_flight = self.in_flight.saturating_sub(1);
        if !self.current(ticket) {
            return (false, Vec::new());
        }
        self.requested.remove(&ticket.key);
        self.clock += 1;
        let mut dropped = Vec::new();
        if let Some(old) = self.entries.insert(
            ticket.key,
            Entry {
                image,
                bytes,
                stale: false,
                used: self.clock,
            },
        ) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
            dropped.push(old.image);
        }
        self.bytes += bytes;
        dropped.extend(self.evict(ticket.key));
        (true, dropped)
    }

    /// A request failed; the tile may be asked for again.
    pub(crate) fn failed(&mut self, ticket: Ticket) {
        self.in_flight = self.in_flight.saturating_sub(1);
        if self.current(ticket) {
            self.requested.remove(&ticket.key);
            self.failed.insert(ticket.key);
        }
    }

    const fn current(&self, ticket: Ticket) -> bool {
        ticket.revision == self.revision && ticket.key.scale_milli == self.scale_milli
    }

    /// Switches to another scale. Answers still on their way for the old one are ignored; its
    /// tiles stay as stand-ins (see [`Self::stand_ins`]) and older ones are dropped (and
    /// returned). Going back to the scale just left uses its tiles again.
    pub(crate) fn set_scale(&mut self, scale_milli: u32) -> Vec<I> {
        let previous = self.scale_milli;
        if scale_milli == previous {
            return Vec::new();
        }
        self.scale_milli = scale_milli;
        self.requested.clear();
        self.failed.clear();
        if !self.entries.keys().any(|key| key.scale_milli == previous) {
            // A quick pinch passed that scale before any tile arrived: keep the stand-ins.
            return Vec::new();
        }
        self.remove_where(|key| key.scale_milli != previous && key.scale_milli != scale_milli)
    }

    /// Tiles of the scale before the current one, to stretch over the view until the tiles of
    /// the current scale arrive.
    pub(crate) fn stand_ins(&self) -> Vec<(TileKey, I)> {
        self.entries
            .iter()
            .filter(|(key, _)| key.scale_milli != self.scale_milli)
            .map(|(key, entry)| (*key, entry.image.clone()))
            .collect()
    }

    /// Drops the stand-ins once the current scale covers the view (and returns them).
    pub(crate) fn drop_stand_ins(&mut self) -> Vec<I> {
        let current = self.scale_milli;
        self.remove_where(|key| key.scale_milli != current)
    }

    fn remove_where(&mut self, remove: impl Fn(&TileKey) -> bool) -> Vec<I> {
        let keys: Vec<TileKey> = self
            .entries
            .keys()
            .filter(|key| remove(key))
            .copied()
            .collect();
        keys.into_iter()
            .filter_map(|key| self.entries.remove(&key))
            .map(|entry| {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                entry.image
            })
            .collect()
    }

    /// Drops every tile, for a new document size. Answers on their way are ignored.
    pub(crate) fn clear(&mut self) -> Vec<I> {
        self.bump();
        self.bytes = 0;
        self.entries.drain().map(|(_, entry)| entry.image).collect()
    }

    /// Everything changed: tiles stay on screen until their new pixels arrive.
    pub(crate) fn mark_all_stale(&mut self) {
        self.bump();
        for entry in self.entries.values_mut() {
            entry.stale = true;
        }
    }

    /// The tiles `keys` changed; they stay on screen until their new pixels arrive.
    pub(crate) fn mark_stale(&mut self, keys: &[TileKey]) {
        if keys.is_empty() {
            return;
        }
        // An answer on its way may hold the old pixels of any of them.
        self.bump();
        for key in keys {
            if let Some(entry) = self.entries.get_mut(key) {
                entry.stale = true;
            }
        }
    }

    fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.requested.clear();
        self.failed.clear();
    }

    /// Drops the least recently drawn tiles (never `keep`) until the budget holds.
    fn evict(&mut self, keep: TileKey) -> Vec<I> {
        let mut dropped = Vec::new();
        while self.bytes > self.budget {
            let Some(oldest) = self
                .entries
                .iter()
                .filter(|(key, _)| **key != keep)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                dropped.push(entry.image);
            }
        }
        dropped
    }

    /// Whether the tile is cached (also while stale).
    pub(crate) fn has(&self, key: &TileKey) -> bool {
        self.entries.contains_key(key)
    }

    /// Decoded bytes held now.
    #[cfg(test)]
    pub(crate) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Requests on their way.
    #[cfg(test)]
    pub(crate) const fn in_flight(&self) -> usize {
        self.in_flight
    }
}

#[cfg(test)]
mod tests;
