//! Paired devices: listing, reloading from disk, and revoking.

use std::sync::PoisonError;

use tracing::warn;

use super::RemoteBridge;
use crate::auth::PairedDeviceInfo;
use crate::error::RemoteError;
use crate::protocol::{ConnectCall, RemoteCommand};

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

    /// Removes what the computer `client_id` can use here and closes its sessions. `blocks` keeps it
    /// away until the user scans it again.
    ///
    /// # Errors
    /// It has no access any more, but that could not be saved.
    pub fn remove_computer(&self, client_id: &str, blocks: bool) -> Result<(), RemoteError> {
        let Ok(mut guard) = self.inner.auth.write() else {
            return Ok(());
        };
        let removed = guard.remove_client(client_id, blocks);
        self.inner.push.follow(&guard);
        drop(guard);
        if !matches!(removed, Ok(false)) {
            self.notify_revoked();
        }
        removed.map(|_| ())
    }

    /// Whether the user ended the access `token`.
    pub(crate) fn was_ended(&self, token: &str) -> bool {
        let auth = self.inner.auth.read();
        let auth = auth.unwrap_or_else(PoisonError::into_inner);
        auth.was_ended(token)
    }

    /// The device leaves by itself: it may come back without a code. Closes its open sessions.
    pub(crate) fn sign_out(&self, token: &str) {
        let Ok(mut guard) = self.inner.auth.write() else {
            return;
        };
        let computer = guard.computer_with(token);
        // A problem was logged there, and the device cannot do anything about it.
        let removed = guard.sign_out(token);
        // One that only pairs again has its new access already.
        let left = computer.filter(|id| !guard.has_client(id));
        self.inner.push.follow(&guard);
        drop(guard);
        if !matches!(removed, Ok(false)) {
            self.notify_revoked();
        }
        if let Some(host_id) = left {
            let told = self.send_command(RemoteCommand::Connect(ConnectCall::Left { host_id }));
            if let Err(error) = told {
                warn!(%error, "Nobody hears that another computer signed out");
            }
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
