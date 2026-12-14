//! Values of the settings an extension declares in its manifest (`[[settings]]`).
//!
//! The host sends the effective values with every per-action request
//! ([`crate::extension::Envelope::settings`]) and in the session handshake
//! ([`crate::session::HostMessage::Hello`]). A value set for the open project replaces the
//! global one; a value the user never set is the manifest `default`. Settings of type `secret`
//! are only present while the user stored one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::extension::Secret;

/// Most settings one extension may declare.
pub const MAX_SETTINGS: usize = 32;

/// Effective setting values by setting id.
///
/// `Debug` lists only the ids, so logging a request never shows a value or a secret.
///
/// Since API 1.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Settings(BTreeMap<String, Value>);

impl Settings {
    /// No values.
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// No values: the extension declares no settings.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Number of values.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Sets the value of `id`, replacing an earlier one.
    pub fn insert(&mut self, id: impl Into<String>, value: Value) {
        self.0.insert(id.into(), value);
    }

    /// The raw value of `id`.
    pub fn get(&self, id: &str) -> Option<&Value> {
        self.0.get(id)
    }

    /// The value of a `boolean` setting.
    pub fn bool(&self, id: &str) -> Option<bool> {
        self.get(id).and_then(Value::as_bool)
    }

    /// The value of a `string` or `choice` setting.
    pub fn string(&self, id: &str) -> Option<&str> {
        self.get(id).and_then(Value::as_str)
    }

    /// The value of a `number` setting.
    pub fn number(&self, id: &str) -> Option<f64> {
        self.get(id).and_then(Value::as_f64)
    }

    /// The stored value of a `secret` setting, wrapped so that `Debug` hides it.
    pub fn secret(&self, id: &str) -> Option<Secret> {
        self.string(id).map(|value| Secret::new(value.to_owned()))
    }

    /// Setting ids with a value.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_set().entries(self.0.keys()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_getters_and_debug_without_values() {
        let mut settings = Settings::default();
        settings.insert("verbose", Value::Bool(true));
        settings.insert("limit", serde_json::json!(25));
        settings.insert("token", Value::String("token-123".into()));
        assert_eq!(settings.bool("verbose"), Some(true));
        assert_eq!(settings.number("limit"), Some(25.0));
        assert_eq!(settings.string("limit"), None);
        assert_eq!(
            settings
                .secret("token")
                .map(|secret| secret.expose().to_owned()),
            Some("token-123".to_owned())
        );
        let debug = format!("{settings:?}");
        assert!(debug.contains("token") && !debug.contains("token-123"));
        assert!(!debug.contains("25"));
    }

    #[test]
    fn encodes_as_a_plain_object() -> serde_json::Result<()> {
        let mut settings = Settings::default();
        settings.insert("mode", Value::String("fast".into()));
        assert_eq!(serde_json::to_string(&settings)?, r#"{"mode":"fast"}"#);
        let decoded: Settings = serde_json::from_str(r#"{"mode":"fast"}"#)?;
        assert_eq!(decoded, settings);
        Ok(())
    }
}
