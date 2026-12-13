//! A small, bounded cache of file pages for drawing the visible rows.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// Pages a tab keeps (64 pages × 64 KiB = 4 MiB); the oldest page is dropped first.
pub const PAGE_CACHE_PAGES: usize = 64;

/// A page of an opened file: the source's id and the page index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageKey {
    /// [`super::FileSource::id`].
    pub source: u64,
    /// Page index ([`super::PAGE_SIZE`] bytes each).
    pub page: u64,
}

/// Loaded pages, oldest first out.
#[derive(Debug, Clone)]
pub struct PageCache {
    pages: HashMap<PageKey, Arc<[u8]>>,
    order: VecDeque<PageKey>,
    capacity: usize,
}

impl Default for PageCache {
    fn default() -> Self {
        Self::with_capacity(PAGE_CACHE_PAGES)
    }
}

impl PageCache {
    /// A cache that keeps at most `capacity` pages (at least one).
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            pages: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    /// The page, if it is loaded.
    pub fn get(&self, key: PageKey) -> Option<&Arc<[u8]>> {
        self.pages.get(&key)
    }

    /// Whether the page is loaded.
    pub fn contains(&self, key: PageKey) -> bool {
        self.pages.contains_key(&key)
    }

    /// Stores a loaded page, dropping the oldest one when full.
    pub fn insert(&mut self, key: PageKey, page: Arc<[u8]>) {
        if self.pages.insert(key, page).is_some() {
            return;
        }
        self.order.push_back(key);
        while self.order.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.pages.remove(&oldest);
            }
        }
    }

    /// Number of loaded pages.
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// Whether no page is loaded.
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Forgets every page.
    pub fn clear(&mut self) {
        self.pages.clear();
        self.order.clear();
    }
}
