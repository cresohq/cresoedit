//! Paired devices: listing, reloading from disk, and revoking.

use super::RemoteBridge;
use crate::auth::PairedDeviceInfo;

impl RemoteBridge {
    /// Lists all paired devices safe for UI display.
    #[must_use]
    pub fn list_devices(&self) -> Vec<PairedDeviceInfo> {
        self.inner
            .auth
            .read()
            .map_or_else(|_| Vec::new(), |guard| guard.list_devices())
    }

    /// Reloads the paired devices from disk (another CresoEdit process may have changed them).
    pub fn reload_devices(&self) {
        if let Ok(mut guard) = self.inner.auth.write() {
            guard.reload_devices();
            self.inner.push.follow(&guard);
        }
    }

    /// Returns `true` when at least one mobile device is currently paired.
    #[must_use]
    pub fn has_paired_devices(&self) -> bool {
        self.inner
            .auth
            .read()
            .is_ok_and(|guard| !guard.list_devices().is_empty())
    }

    /// Revokes a single paired device by ID and closes its open WebSocket sessions.
    pub fn revoke_device(&self, device_id: &str) -> bool {
        let removed = self.inner.auth.write().is_ok_and(|mut guard| {
            let removed = guard.revoke_device(device_id);
            self.inner.push.follow(&guard);
            removed
        });
        if removed {
            self.notify_revoked();
        }
        removed
    }

    /// Revokes all paired devices and closes every open WebSocket session.
    pub fn revoke_all_devices(&self) {
        let removed = self.inner.auth.write().is_ok_and(|mut guard| {
            let removed = guard.revoke_all();
            self.inner.push.follow(&guard);
            removed
        });
        if removed {
            self.notify_revoked();
        }
    }

    /// Wakes every open WebSocket session so it checks whether its device is still paired.
    /// Called after the auth lock was released, so the sessions see the new device list.
    fn notify_revoked(&self) {
        self.inner
            .revocations
            .send_modify(|revision| *revision = revision.wrapping_add(1));
        self.tell_news();
    }
}
