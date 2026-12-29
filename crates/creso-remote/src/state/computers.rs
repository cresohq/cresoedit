//! The other computers that are connected. They see the chats without the snapshots for phones, so
//! they count apart from [`RemoteBridge::connected_clients`].

use std::sync::atomic::Ordering;

use super::RemoteBridge;

impl RemoteBridge {
    /// Number of other computers that are connected.
    #[must_use]
    pub fn connected_computers(&self) -> usize {
        self.inner.connected_computers.load(Ordering::Relaxed)
    }

    pub(crate) fn count_computer(&self, connected: bool) {
        let count = &self.inner.connected_computers;
        if connected {
            count.fetch_add(1, Ordering::Relaxed);
        } else {
            count.fetch_sub(1, Ordering::Relaxed);
        }
        self.tell_news();
    }
}
