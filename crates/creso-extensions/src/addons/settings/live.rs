//! The settings of one extension in one window: stored values pushed by the UI, resolved into
//! effective values whenever a request or session is built.

use std::sync::{Arc, Mutex, PoisonError};

use creso_extension_api::settings::Settings;

use super::{SecretStore, SettingContribution, SettingType, StoredValues, resolve};

/// Settings of one extension, shared by its commands, document sidebar and sessions in a window.
/// Exists only for extensions that declare settings.
#[derive(Debug, Clone)]
pub struct LiveSettings(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    extension: String,
    schema: Arc<[SettingContribution]>,
    secrets: Option<SecretStore>,
    stored: Mutex<Stored>,
    /// Held while values are resolved and sent, so a later change is never overtaken.
    sending: Mutex<()>,
}

#[derive(Debug, Default, PartialEq)]
struct Stored {
    global: StoredValues,
    project: StoredValues,
}

impl LiveSettings {
    /// Settings of `extension`, or `None` when it declares none. Secrets come from `secrets`.
    pub fn new(
        extension: &str,
        schema: &[SettingContribution],
        secrets: Option<SecretStore>,
    ) -> Option<Self> {
        (!schema.is_empty()).then(|| {
            Self(Arc::new(Inner {
                extension: extension.to_owned(),
                schema: schema.into(),
                secrets,
                stored: Mutex::default(),
                sending: Mutex::new(()),
            }))
        })
    }

    /// Package id of the extension.
    pub fn extension(&self) -> &str {
        &self.0.extension
    }

    /// The declared settings.
    pub fn schema(&self) -> &[SettingContribution] {
        &self.0.schema
    }

    /// Replaces the stored global values and the open project's overrides. Returns whether
    /// anything changed. Cheap; runs on the UI thread.
    pub fn set_stored(&self, global: StoredValues, project: StoredValues) -> bool {
        let next = Stored { global, project };
        let mut stored = self.0.stored.lock().unwrap_or_else(PoisonError::into_inner);
        if *stored == next {
            return false;
        }
        *stored = next;
        true
    }

    /// Resolves the current values and hands them to `send`, one call at a time. Whichever call
    /// runs last sends the newest values. Call off the UI thread.
    pub fn send_current(&self, send: impl FnOnce(&Settings)) {
        let _sending = self
            .0
            .sending
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        send(&self.resolve());
    }

    /// The effective values for a request, including stored secrets. Reads the secret files
    /// when the extension declares a secret: call off the UI thread.
    pub fn resolve(&self) -> Settings {
        let stored = self.0.stored.lock().unwrap_or_else(PoisonError::into_inner);
        let has_secrets = self
            .0
            .schema
            .iter()
            .any(|setting| setting.kind == SettingType::Secret);
        let secrets = self.0.secrets.as_ref().filter(|_| has_secrets);
        resolve(
            &self.0.schema,
            Some(&stored.global),
            Some(&stored.project),
            |setting| {
                secrets.and_then(|store| {
                    store
                        .read(&self.0.extension, setting)
                        .inspect_err(|error| {
                            tracing::warn!(
                                extension = %self.0.extension,
                                setting,
                                %error,
                                "could not read an extension secret"
                            );
                        })
                        .ok()
                        .flatten()
                })
            },
        )
    }
}
