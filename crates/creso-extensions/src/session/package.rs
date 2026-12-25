//! The one session a package has per window. Its views, custom editors, language tools and
//! commands share the process, so they share the extension's state. The first of them that is
//! used starts it, and it ends when the last one lets go.

use std::sync::Arc;

use creso_extension_api::extension::EVENT_CAPABILITY;
use creso_extension_api::session::PURPOSE;
use creso_extension_api::{editors, language, ui};

use super::{Session, SessionConfig, SessionKey, SessionProgram, SessionRegistry};
use crate::ExtensionError;
use crate::addons::AddonManifest;

/// Everything this editor can use when the extension supports it.
const CAPABILITIES: [&str; 14] = [
    ui::CAPABILITY,
    ui::OPEN_URL_CAPABILITY,
    editors::CAPABILITY,
    EVENT_CAPABILITY,
    language::CAPABILITY,
    language::PUBLISH_CAPABILITY,
    language::HOVER_CAPABILITY,
    language::COMPLETION_CAPABILITY,
    language::FORMATTING_CAPABILITY,
    language::COLORS_CAPABILITY,
    language::DECORATIONS_CAPABILITY,
    language::DEFINITION_CAPABILITY,
    language::REFERENCES_CAPABILITY,
    language::RENAME_CAPABILITY,
];

/// Capabilities a package cannot work without, from what its manifest declares.
pub(crate) fn required(manifest: &AddonManifest) -> Vec<String> {
    [
        (ui::CAPABILITY, manifest.views.is_empty()),
        (editors::CAPABILITY, manifest.editors.is_empty()),
        (language::CAPABILITY, manifest.language_tools.is_empty()),
    ]
    .into_iter()
    .filter(|(_, unused)| !unused)
    .map(|(capability, _)| capability.to_owned())
    .collect()
}

fn config(program: &SessionProgram) -> SessionConfig {
    let optional = CAPABILITIES
        .iter()
        .filter(|name| !program.required.iter().any(|required| required == *name))
        .map(|&name| name.to_owned())
        .collect();
    SessionConfig {
        required: program.required.clone(),
        optional,
        // Several owners share it.
        max_pending: 192,
        queue: 384,
        ..SessionConfig::new(PURPOSE)
    }
}

impl SessionKey {
    /// The session that `extension_id` has in `window`.
    pub fn package(window: u64, extension_id: impl Into<String>) -> Self {
        Self {
            window,
            extension_id: extension_id.into(),
            purpose: PURPOSE.to_owned(),
        }
    }

    /// Whether this is a package session, not an agent target's own process.
    pub fn is_package(&self) -> bool {
        self.purpose == PURPOSE
    }
}

impl SessionRegistry {
    /// The running package session for `key`, started when needed, whatever it supports.
    pub(crate) fn package_session(
        &self,
        key: &SessionKey,
        program: &SessionProgram,
    ) -> Result<Arc<Session>, ExtensionError> {
        self.acquire(key, || Session::start(program, &config(program)))
    }

    /// The running package session for `key`, started when needed.
    ///
    /// # Errors
    /// See [`Self::acquire`], and [`ExtensionError::Incompatible`] when the extension does not
    /// support `capability`.
    pub fn package(
        &self,
        key: &SessionKey,
        program: &SessionProgram,
        capability: &str,
    ) -> Result<Arc<Session>, ExtensionError> {
        let session = self.package_session(key, program)?;
        if session.supports(capability) {
            Ok(session)
        } else {
            Err(unsupported(capability))
        }
    }
}

pub(crate) fn unsupported(capability: &str) -> ExtensionError {
    ExtensionError::Incompatible(format!(
        "The extension does not support “{capability}”. Update the extension"
    ))
}
