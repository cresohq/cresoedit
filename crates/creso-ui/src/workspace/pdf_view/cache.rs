//! One bitmap cache shared by every PDF tab, limited by bytes.
//!
//! The policy ([`LruBudget`]) is pure: least recently used entries go first, but entries the
//! caller protects (pages on screen) only after every unprotected one. Evicted images must also
//! leave the GPU atlas, so [`BitmapCache`] hands them back for `drop_image`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;

use creso_extensions::paged_api::PageRotation;
use gpui_kit::RenderImage;

/// Byte budget shared by all PDF tabs.
pub(crate) const BITMAP_BUDGET: u64 = 192 * 1024 * 1024;

/// LRU bookkeeping by key and size.
#[derive(Debug)]
pub(crate) struct LruBudget<K> {
    budget: u64,
    used: u64,
    tick: u64,
    entries: HashMap<K, (u64, u64)>,
}

impl<K: Eq + Hash + Clone> LruBudget<K> {
    pub(crate) fn new(budget: u64) -> Self {
        Self {
            budget,
            used: 0,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) const fn used(&self) -> u64 {
        self.used
    }

    pub(crate) fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// Marks `key` as just used.
    pub(crate) fn touch(&mut self, key: &K) {
        self.tick += 1;
        if let Some(entry) = self.entries.get_mut(key) {
            entry.1 = self.tick;
        }
    }

    /// Adds or replaces `key` and returns the keys evicted to stay within the budget. The new
    /// entry itself is never evicted, even when it alone exceeds the budget.
    pub(crate) fn insert(&mut self, key: &K, bytes: u64, protected: impl Fn(&K) -> bool) -> Vec<K> {
        self.tick += 1;
        if let Some((old, _)) = self.entries.insert(key.clone(), (bytes, self.tick)) {
            self.used -= old;
        }
        self.used += bytes;
        let mut evicted = Vec::new();
        while self.used > self.budget {
            let victim = self
                .entries
                .iter()
                .filter(|(candidate, _)| *candidate != key)
                .min_by_key(|(candidate, (_, used))| (protected(candidate), *used))
                .map(|(candidate, _)| candidate.clone());
            let Some(victim) = victim else {
                break;
            };
            if let Some((size, _)) = self.entries.remove(&victim) {
                self.used -= size;
            }
            evicted.push(victim);
        }
        evicted
    }

    /// Removes every key matching `predicate` and returns them.
    pub(crate) fn remove_where(&mut self, predicate: impl Fn(&K) -> bool) -> Vec<K> {
        let removed: Vec<K> = self
            .entries
            .keys()
            .filter(|key| predicate(key))
            .cloned()
            .collect();
        for key in &removed {
            if let Some((size, _)) = self.entries.remove(key) {
                self.used -= size;
            }
        }
        removed
    }
}

/// Identifies one rendered bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BitmapKey {
    /// The tab's session (a new session after a save gets a new id).
    pub(crate) session: u64,
    pub(crate) source: u32,
    pub(crate) rotation: PageRotation,
    /// Render scale in thousandths of a pixel per point.
    pub(crate) scale_milli: u32,
    pub(crate) tile: Option<(u32, u32, u32, u32)>,
}

#[derive(Debug)]
struct Inner {
    policy: LruBudget<BitmapKey>,
    images: HashMap<BitmapKey, Arc<RenderImage>>,
}

/// Shared handle; clones refer to the same cache.
#[derive(Debug, Clone)]
pub(crate) struct BitmapCache(Rc<RefCell<Inner>>);

impl Default for BitmapCache {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Inner {
            policy: LruBudget::new(BITMAP_BUDGET),
            images: HashMap::new(),
        })))
    }
}

impl BitmapCache {
    pub(crate) fn get(&self, key: &BitmapKey) -> Option<Arc<RenderImage>> {
        let mut inner = self.0.borrow_mut();
        let image = inner.images.get(key).cloned()?;
        inner.policy.touch(key);
        Some(image)
    }

    /// Any bitmap of `source` in `session` at this rotation, preferring the scale closest to
    /// `scale_milli` (drawn scaled while the sharp one renders).
    pub(crate) fn closest(
        &self,
        session: u64,
        source: u32,
        rotation: PageRotation,
        scale_milli: u32,
    ) -> Option<Arc<RenderImage>> {
        let inner = self.0.borrow();
        inner
            .images
            .iter()
            .filter(|(key, _)| {
                key.session == session
                    && key.source == source
                    && key.rotation == rotation
                    && key.tile.is_none()
            })
            .min_by_key(|(key, _)| key.scale_milli.abs_diff(scale_milli))
            .map(|(_, image)| image.clone())
    }

    pub(crate) fn contains(&self, key: &BitmapKey) -> bool {
        self.0.borrow().policy.contains(key)
    }

    /// Stores an image; returns evicted images to drop from the GPU atlas.
    pub(crate) fn insert(
        &self,
        key: BitmapKey,
        image: Arc<RenderImage>,
        bytes: u64,
        protected: impl Fn(&BitmapKey) -> bool,
    ) -> Vec<Arc<RenderImage>> {
        let mut inner = self.0.borrow_mut();
        let evicted = inner.policy.insert(&key, bytes, protected);
        let mut dropped: Vec<Arc<RenderImage>> = evicted
            .iter()
            .filter_map(|key| inner.images.remove(key))
            .collect();
        if let Some(old) = inner.images.insert(key, image) {
            dropped.push(old);
        }
        dropped
    }

    /// Removes the bitmaps of one session (tab closed or reopened after a save).
    pub(crate) fn remove_session(&self, session: u64) -> Vec<Arc<RenderImage>> {
        self.remove_where(|key| key.session == session)
    }

    /// Removes the bitmaps of a session that `keep` rejects (pages far off screen).
    pub(crate) fn remove_where(
        &self,
        predicate: impl Fn(&BitmapKey) -> bool,
    ) -> Vec<Arc<RenderImage>> {
        let mut inner = self.0.borrow_mut();
        let removed = inner.policy.remove_where(predicate);
        removed
            .iter()
            .filter_map(|key| inner.images.remove(key))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::LruBudget;

    #[test]
    fn evicts_least_recent_unprotected_entries_first() {
        let mut lru = LruBudget::new(100);
        assert_eq!(lru.insert(&"a", 40, |_| false), Vec::<&str>::new());
        assert_eq!(lru.insert(&"b", 40, |_| false), Vec::<&str>::new());
        lru.touch(&"a");
        // "b" is older than "a" now.
        assert_eq!(lru.insert(&"c", 40, |_| false), vec!["b"]);
        assert_eq!(lru.used(), 80);
        // "a" is protected (on screen): "c" goes even though it is newer.
        assert_eq!(lru.insert(&"d", 40, |key| *key == "a"), vec!["c"]);
        // Protected entries go last, when nothing else is left.
        assert_eq!(lru.insert(&"e", 90, |key| *key == "a"), vec!["d", "a"]);
        assert_eq!(lru.used(), 90);
    }

    #[test]
    fn oversized_entries_stay_and_replacements_update_sizes() {
        let mut lru = LruBudget::new(10);
        assert_eq!(lru.insert(&"big", 50, |_| false), Vec::<&str>::new());
        assert!(lru.contains(&"big"));
        assert_eq!(lru.insert(&"big", 5, |_| false), Vec::<&str>::new());
        assert_eq!(lru.used(), 5);
        lru.insert(&"x", 3, |_| false);
        assert_eq!(lru.remove_where(|key| key.starts_with('b')), vec!["big"]);
        assert_eq!(lru.used(), 3);
    }
}
