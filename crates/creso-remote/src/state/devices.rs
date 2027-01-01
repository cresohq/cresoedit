//! Paired devices: listing, reloading from disk, and revoking.

use super::RemoteBridge;
use crate::auth::PairedDeviceInfo;
use crate::error::RemoteError;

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
    ///
    /// # Errors
    /// The device has no access any more, but the list could not be saved.
    pub fn revoke_device(&self, device_id: &str) -> Result<bool, RemoteError> {
        let Ok(mut guard) = self.inner.auth.write() else {
            return Ok(false);
        };
        let removed = guard.revoke_device(device_id);
        self.inner.push.follow(&guard);
        drop(guard);
        if !matches!(removed, Ok(false)) {
            self.notify_revoked();
        }
        removed
    }

    /// The device leaves by itself: it may come back without a code. Closes its open sessions.
    pub(crate) fn sign_out(&self, token: &str) {
        let Ok(mut guard) = self.inner.auth.write() else {
            return;
        };
        // A problem was logged there, and the device cannot do anything about it.
        let removed = guard.sign_out(token);
        self.inner.push.follow(&guard);
        drop(guard);
        if !matches!(removed, Ok(false)) {
            self.notify_revoked();
        }
    }

    /// Revokes all paired devices and closes every open WebSocket session.
    ///
    /// # Errors
    /// No device has access any more, but the list could not be saved.
    pub fn revoke_all_devices(&self) -> Result<(), RemoteError> {
        let Ok(mut guard) = self.inner.auth.write() else {
            return Ok(());
        };
        let removed = guard.revoke_all();
        self.inner.push.follow(&guard);
        drop(guard);
        if !matches!(removed, Ok(false)) {
            self.notify_revoked();
        }
        removed.map(|_| ())
    }

    /// Wakes every open WebSocket session so it checks whether its device is still paired.
    /// Called after the auth lock was released, so the sessions see the new device list.
    pub(super) fn notify_revoked(&self) {
        self.inner
            .revocations
            .send_modify(|revision| *revision = revision.wrapping_add(1));
        self.tell_news();
    }
}
