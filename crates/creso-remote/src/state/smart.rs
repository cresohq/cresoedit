//! Smart Connect as the bridge knows it: its state for the settings, and who a device is.

use std::sync::{PoisonError, RwLock};

use super::RemoteBridge;
use crate::smart::SmartStatus;

/// Empty while Smart Connect is off.
#[derive(Debug, Default)]
pub(super) struct Smart {
    status: RwLock<Option<SmartStatus>>,
    /// The identity other devices reach this computer with.
    #[cfg(feature = "smart-connect")]
    host: RwLock<Option<std::sync::Arc<creso_smart::Host>>>,
}

impl RemoteBridge {
    /// `None` while Smart Connect is off.
    #[must_use]
    pub fn smart_status(&self) -> Option<SmartStatus> {
        let status = self.inner.smart.status.read();
        status.unwrap_or_else(PoisonError::into_inner).clone()
    }

    #[cfg(feature = "smart-connect")]
    pub(crate) fn set_smart_status(&self, now: Option<SmartStatus>) {
        let status = self.inner.smart.status.write();
        let mut status = status.unwrap_or_else(PoisonError::into_inner);
        let changed = *status != now;
        *status = now;
        drop(status);
        if changed {
            self.tell_news();
        }
    }

    /// The text that a new device pairs with from anywhere, while there is a code and Smart Connect
    /// runs.
    #[must_use]
    pub fn invitation(&self) -> Option<String> {
        let pairing = self.active_pairing()?;
        let lasts = pairing
            .expires_at
            .checked_duration_since(std::time::Instant::now())?;
        self.invitation_with(&pairing.code, lasts)
    }

    /// An invitation with the one-time `code` or ticket, which is good for `lasts`. `None` while
    /// Smart Connect does not run.
    #[cfg_attr(
        not(feature = "smart-connect"),
        expect(
            clippy::missing_const_for_fn,
            clippy::unused_self,
            reason = "does more with Smart Connect"
        )
    )]
    pub(crate) fn invitation_with(&self, code: &str, lasts: std::time::Duration) -> Option<String> {
        #[cfg(feature = "smart-connect")]
        return Some(self.smart_host()?.invitation(code, lasts).to_string());
        #[cfg(not(feature = "smart-connect"))]
        {
            let _ = (code, lasts);
            None
        }
    }
}

#[cfg(feature = "smart-connect")]
impl RemoteBridge {
    pub(crate) fn smart_host(&self) -> Option<std::sync::Arc<creso_smart::Host>> {
        let host = self.inner.smart.host.read();
        host.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn set_smart_host(&self, now: Option<std::sync::Arc<creso_smart::Host>>) {
        let host = self.inner.smart.host.write();
        *host.unwrap_or_else(PoisonError::into_inner) = now;
        self.tell_news();
    }

    /// Who the device with this proven identity is.
    pub(crate) fn admit(&self, identity: &str) -> creso_smart::Admit {
        let auth = self.inner.auth.read();
        let auth = auth.unwrap_or_else(PoisonError::into_inner);
        if auth.knows_identity(identity) {
            creso_smart::Admit::Paired
        } else if auth.active_pairing().is_some() || auth.expects_guests() {
            creso_smart::Admit::Invited
        } else {
            creso_smart::Admit::No
        }
    }

    /// Whether `token` was given to the device with this proven identity.
    pub(crate) fn has_identity(&self, token: &str, identity: &str) -> bool {
        let auth = self.inner.auth.read();
        let auth = auth.unwrap_or_else(PoisonError::into_inner);
        auth.identity_for(token) == Some(identity)
    }

    /// Whether `token` is only good together with a proven identity.
    pub(crate) fn needs_proof(&self, token: &str) -> bool {
        let auth = self.inner.auth.read();
        let auth = auth.unwrap_or_else(PoisonError::into_inner);
        auth.identity_for(token).is_some()
    }

    /// Where the private files of Smart Connect are: next to the list of the devices.
    pub(crate) fn smart_folder(&self) -> std::path::PathBuf {
        let auth = self.inner.auth.read();
        let auth = auth.unwrap_or_else(PoisonError::into_inner);
        auth.store_path().with_file_name("smart-connect")
    }
}
