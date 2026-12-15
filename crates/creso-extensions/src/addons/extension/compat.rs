//! Negotiates the general extension API (`kind = "extension"`) per extension.
//!
//! The general extension API is stable from [`FIRST_STABLE_EXTENSION_API`] (version 1) under the
//! **N-1 rule**: a breaking change bumps `extension::VERSION`, keeps one adapter and fixtures
//! (`fixtures/v<N>/`) for `VERSION - 1`, and deletes any older adapter (`OLDEST_EXTENSION_API`
//! advances to `VERSION - 1`). Extensions built for the current version take the direct path.
//! The session protocol (views, editors, canvases, panels, language tools) has its own version
//! and N-1 adapter in [`session`]. Update and bump every extension in `extensions/` in the same
//! PR. See "Compatibility" in `docs/extension-api.md`.

use std::ops::RangeInclusive;

use creso_extension_api::extension::{Effect, Envelope, Event, VERSION};
use creso_extension_api::settings::Settings;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::ExtensionError;

pub(crate) mod session;

/// First general extension API version covered by the N-1 stability guarantee.
pub(crate) const FIRST_STABLE_EXTENSION_API: u32 = 1;

/// Oldest general extension API version this CresoEdit still runs (N-1 rule: `VERSION - 1`,
/// floored at [`FIRST_STABLE_EXTENSION_API`]).
pub const OLDEST_EXTENSION_API: u32 = if VERSION > FIRST_STABLE_EXTENSION_API {
    VERSION - 1
} else {
    FIRST_STABLE_EXTENSION_API
};

/// Every `api_version` a `kind = "extension"` manifest may declare.
pub const SUPPORTED_EXTENSION_APIS: RangeInclusive<u32> = OLDEST_EXTENSION_API..=VERSION;

/// Sends one encoded request to an extension and decodes its reply.
pub(crate) trait Transport {
    /// Writes `request` and reads one reply of type `T`.
    ///
    /// # Errors
    /// Fails on process, I/O, size, and decoding errors.
    fn exchange<T: DeserializeOwned>(self, request: &impl Serialize) -> Result<T, ExtensionError>;
}

/// The wire shape one extension speaks, chosen from its manifest's `api_version`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    /// [`VERSION`]: events and effects go over the wire unchanged.
    Current,
}

impl Protocol {
    /// The adapter for `api_version`, or `None` outside [`SUPPORTED_EXTENSION_APIS`].
    pub(crate) fn negotiate(api_version: u32) -> Option<Self> {
        (api_version == VERSION).then_some(Self::Current)
    }

    /// The version this adapter speaks on the wire.
    pub(crate) const fn api_version(self) -> u32 {
        match self {
            Self::Current => VERSION,
        }
    }

    /// Sends `event` in this version's shape and returns the reply as a current [`Effect`].
    ///
    /// # Errors
    /// Fails when the transport fails or the reply names another API version.
    pub(crate) fn call(
        self,
        event: Event,
        settings: Settings,
        transport: impl Transport,
    ) -> Result<Effect, ExtensionError> {
        let (api_version, effect) = match self {
            Self::Current => {
                let reply: Envelope<Effect> =
                    transport.exchange(&Envelope::with_settings(event, settings))?;
                (reply.api_version, reply.payload)
            }
        };
        if api_version != self.api_version() {
            return Err(ExtensionError::Incompatible(format!(
                "The extension answered with extension API {api_version}, but its manifest declares version {}",
                self.api_version()
            )));
        }
        Ok(effect)
    }
}

/// The adapter for `api_version`, with the message users see outside the supported range.
///
/// # Errors
/// Fails for versions outside [`SUPPORTED_EXTENSION_APIS`].
pub(crate) fn protocol(api_version: u32) -> Result<Protocol, ExtensionError> {
    Protocol::negotiate(api_version).ok_or_else(|| {
        ExtensionError::Incompatible(
            if api_version > VERSION {
                "The extension needs a newer CresoEdit"
            } else {
                "The extension was built for an extension API this CresoEdit no longer supports"
            }
            .into(),
        )
    })
}

#[cfg(test)]
mod tests;
