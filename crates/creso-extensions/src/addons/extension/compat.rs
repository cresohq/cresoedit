//! Negotiates the general extension API (`kind = "extension"`) per extension.
//!
//! Every extension speaks the API version its manifest declares. This module is the only place
//! that knows how those versions differ: it builds requests in the extension's wire shape and
//! translates its replies up to the current [`Effect`] type. Extensions built for the current
//! version take the direct path without any translation.
//!
//! Adding a breaking change (see "Compatibility" in `docs/extension-api.md`):
//! 1. Copy the wire types the change touches into a module for the old version (`v1.rs`), with
//!    conversions from the current [`Event`] and into the current [`Effect`].
//! 2. Add a [`Protocol`] variant for it, map the old number to it in [`Protocol::negotiate`],
//!    and handle it in [`Protocol::call`].
//! 3. Raise `creso_extension_api::extension::VERSION`, keep the old fixtures in
//!    `compat/fixtures/v<old>/`, and record new ones for the new version.

use std::ops::RangeInclusive;

use creso_extension_api::extension::{Effect, Envelope, Event, VERSION};
use creso_extension_api::settings::Settings;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::ExtensionError;

/// Oldest general extension API version this CresoEdit still runs.
pub const OLDEST_EXTENSION_API: u32 = 1;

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
