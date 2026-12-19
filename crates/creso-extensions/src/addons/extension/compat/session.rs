//! Negotiates the session protocol (views, custom editors, language tools) per session.
//!
//! The session version has its own number, [`creso_extension_api::session::VERSION`]: a session
//! breaking change does not force a general API bump, and the other way round. The host speaks
//! the version it names in `hello`; the extension answers `ready` with a version in
//! [`SUPPORTED_SESSION_APIS`] that is not newer than the host's. Everything that crosses the
//! wire afterwards goes through [`SessionProtocol`], the one place that translates between an
//! older wire shape and the current message types. The current version takes the direct path:
//! messages are borrowed or moved through unchanged, without a copy.
//!
//! A breaking change to `HostMessage`, `ExtensionMessage` or a capability payload bumps
//! `session::VERSION` under the **N-1 rule** (stable from [`FIRST_STABLE_SESSION_API`], version 1):
//! keep one adapter for `VERSION - 1` here, translate in [`SessionProtocol::host`] and
//! [`SessionProtocol::extension`], keep its fixtures in `fixtures/session-v<N>/`, and delete any
//! older adapter (`OLDEST_SESSION_API` advances to `VERSION - 1`). See "Compatibility" in
//! `docs/extension-api.md`.

use std::borrow::Cow;
use std::ops::RangeInclusive;

use creso_extension_api::session::{ExtensionMessage, HostMessage, VERSION};

use crate::ExtensionError;

/// First session protocol version covered by the N-1 stability guarantee.
pub(crate) const FIRST_STABLE_SESSION_API: u32 = 1;

/// Oldest session protocol version this CresoEdit still speaks (N-1 rule: `VERSION - 1`,
/// floored at [`FIRST_STABLE_SESSION_API`]).
pub(crate) const OLDEST_SESSION_API: u32 = if VERSION > FIRST_STABLE_SESSION_API {
    VERSION - 1
} else {
    FIRST_STABLE_SESSION_API
};

/// Every session version an extension may answer with in `ready`.
pub(crate) const SUPPORTED_SESSION_APIS: RangeInclusive<u32> = OLDEST_SESSION_API..=VERSION;

/// The wire shape of one running session, fixed by the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SessionProtocol {
    /// [`VERSION`]: messages go over the wire unchanged.
    #[default]
    Current,
}

impl SessionProtocol {
    /// The adapter for `version`, or `None` outside [`SUPPORTED_SESSION_APIS`].
    pub(crate) const fn negotiate(version: u32) -> Option<Self> {
        if version == VERSION {
            Some(Self::Current)
        } else {
            None
        }
    }

    /// The version this adapter speaks on the wire.
    #[cfg(test)]
    pub(crate) const fn api_version(self) -> u32 {
        match self {
            Self::Current => VERSION,
        }
    }

    /// `message` in this version's wire shape. Borrowed when nothing changes.
    pub(crate) const fn host(self, message: &HostMessage) -> Cow<'_, HostMessage> {
        match self {
            Self::Current => Cow::Borrowed(message),
        }
    }

    /// Whether result values arrive in the current shape, so the reader can hand them to the
    /// caller as JSON text without reading them as a message first. An adapter that rewrites
    /// result values returns `false`.
    pub(crate) const fn raw_results(self) -> bool {
        match self {
            Self::Current => true,
        }
    }

    /// `message` read from this version's wire shape, as a current message.
    pub(crate) const fn extension(self, message: ExtensionMessage) -> ExtensionMessage {
        match self {
            Self::Current => message,
        }
    }
}

/// Picks the adapter for the `ready` answer to a `hello` that named `host_version`.
///
/// # Errors
/// Fails when the extension answers with a version this CresoEdit does not support or one newer
/// than the host asked for, with a message that says which side to update.
pub(crate) fn accept(
    host_version: u32,
    extension_version: u32,
) -> Result<SessionProtocol, ExtensionError> {
    let too_new = extension_version > host_version || extension_version > VERSION;
    let protocol = if too_new || !SUPPORTED_SESSION_APIS.contains(&extension_version) {
        None
    } else {
        SessionProtocol::negotiate(extension_version)
    };
    protocol.ok_or_else(|| {
        ExtensionError::Incompatible(if too_new {
            format!(
                "The extension uses session API {extension_version}, but this editor speaks up to version {}. Update CresoEdit or the extension",
                host_version.min(VERSION)
            )
        } else {
            format!(
                "The extension uses session API {extension_version}, which this editor no longer supports (oldest: {OLDEST_SESSION_API}). Update the extension"
            )
        })
    })
}

#[cfg(test)]
mod tests;
