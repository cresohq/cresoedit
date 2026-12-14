//! Settings an extension declares in its manifest (`[[settings]]`): schema, validation and the
//! effective values sent with every request and session.
//!
//! Values the user changes live in CresoEdit's config (global per extension, overrides per
//! project). Secrets live in files under `extension-credentials/<id>/<setting>` ([`SecretStore`])
//! and never in the config, logs or `Debug` output.

mod live;
mod secrets;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};

use creso_extension_api::settings::{MAX_SETTINGS, Settings};
use serde::Deserialize;
use serde_json::{Number, Value};

pub use self::live::LiveSettings;
pub use self::secrets::SecretStore;
use super::{AddonError, valid_segment};

/// Longest `string` value or default in UTF-8 bytes.
pub const MAX_STRING: usize = 4096;
/// Longest secret in UTF-8 bytes.
pub const MAX_SECRET: usize = 8192;
/// Most options of a `choice` setting.
const MAX_OPTIONS: usize = 32;

/// Stored values of one extension by setting id, as kept in the config.
pub type StoredValues = BTreeMap<String, Value>;

/// Kind of value and the control the Settings page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingType {
    /// On or off.
    Boolean,
    /// One line of text.
    String,
    /// A number, optionally between `min` and `max`.
    Number,
    /// One of `options`.
    Choice,
    /// A credential such as an API token. Never shown after it is stored.
    Secret,
}

/// Where a value applies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingScope {
    /// One value for every project.
    #[default]
    Global,
    /// A project may override the global value.
    Project,
}

/// One `[[settings]]` entry of an extension manifest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SettingContribution {
    /// Id local to the extension, sent as the key of its value.
    pub id: String,
    /// Label on the Settings page.
    pub title: String,
    /// Optional explanation under the label.
    #[serde(default)]
    pub description: Option<String>,
    /// Kind of value.
    #[serde(rename = "type")]
    pub kind: SettingType,
    /// Smallest allowed `number`.
    #[serde(default)]
    pub min: Option<Number>,
    /// Largest allowed `number`.
    #[serde(default)]
    pub max: Option<Number>,
    /// Values of a `choice` setting.
    #[serde(default)]
    pub options: Vec<String>,
    /// Value while the user set none. Not allowed for secrets.
    #[serde(default)]
    pub default: Option<Value>,
    /// Whether projects may override the value.
    #[serde(default)]
    pub scope: SettingScope,
}

impl SettingContribution {
    /// Whether `value` fits this setting's type and limits. Secrets are never stored as values.
    pub fn accepts(&self, value: &Value) -> bool {
        match (self.kind, value) {
            (SettingType::Boolean, Value::Bool(_)) => true,
            (SettingType::String, Value::String(text)) => valid_string(text),
            (SettingType::Number, Value::Number(number)) => number.as_f64().is_some_and(|number| {
                number.is_finite()
                    && self.min_value().is_none_or(|min| number >= min)
                    && self.max_value().is_none_or(|max| number <= max)
            }),
            (SettingType::Choice, Value::String(text)) => self.options.contains(text),
            _ => false,
        }
    }

    /// Smallest allowed number.
    pub fn min_value(&self) -> Option<f64> {
        self.min.as_ref().and_then(Number::as_f64)
    }

    /// Largest allowed number.
    pub fn max_value(&self) -> Option<f64> {
        self.max.as_ref().and_then(Number::as_f64)
    }

    /// The value in effect: the project override, then the global value, then the default.
    /// Stored values that no longer fit (for example after an update changed the options) are
    /// skipped. Secrets resolve through [`resolve`] instead.
    pub fn effective<'a>(
        &'a self,
        global: Option<&'a StoredValues>,
        project: Option<&'a StoredValues>,
    ) -> Option<&'a Value> {
        let project = project.filter(|_| self.scope == SettingScope::Project);
        [project, global]
            .into_iter()
            .flatten()
            .filter_map(|values| values.get(&self.id))
            .chain(self.default.as_ref())
            .find(|value| self.accepts(value))
    }

    fn validate(&self, credential_help: bool) -> Result<(), &'static str> {
        if !valid_segment(&self.id) {
            return Err("ids use lowercase letters, digits and hyphens (at most 64)");
        }
        if invalid_text(&self.title, 100) {
            return Err("the title must be a short single line");
        }
        if self
            .description
            .as_deref()
            .is_some_and(|text| invalid_text(text, 500))
        {
            return Err("the description must be a single line of at most 500 bytes");
        }
        if self.kind != SettingType::Number && (self.min.is_some() || self.max.is_some()) {
            return Err("only number settings take min and max");
        }
        if let (Some(min), Some(max)) = (self.min_value(), self.max_value())
            && min > max
        {
            return Err("min is larger than max");
        }
        if self.kind == SettingType::Choice {
            let mut seen = HashSet::new();
            if self.options.is_empty()
                || self.options.len() > MAX_OPTIONS
                || self
                    .options
                    .iter()
                    .any(|option| invalid_text(option, 100) || !seen.insert(option))
            {
                return Err("a choice needs 1 to 32 different, short options");
            }
        } else if !self.options.is_empty() {
            return Err("only choice settings take options");
        }
        if self.kind == SettingType::Secret {
            if self.default.is_some() {
                return Err("secrets cannot have a default");
            }
            if self.scope == SettingScope::Project {
                return Err("secrets are always global");
            }
            if credential_help {
                return Err("secrets cannot be combined with credential_help");
            }
        } else if self
            .default
            .as_ref()
            .is_some_and(|value| !self.accepts(value))
        {
            return Err("the default does not match the type, options or limits");
        }
        Ok(())
    }
}

/// Checks the `[[settings]]` of a `kind = "extension"` manifest.
pub(super) fn validate(
    settings: &[SettingContribution],
    credential_help: bool,
) -> Result<(), AddonError> {
    if settings.len() > MAX_SETTINGS {
        return Err(AddonError::Invalid(
            "an extension declares at most 32 settings",
        ));
    }
    let mut ids = HashSet::new();
    for setting in settings {
        let reason = if ids.insert(setting.id.as_str()) {
            setting.validate(credential_help).err()
        } else {
            Some("the id is used twice")
        };
        if let Some(reason) = reason {
            return Err(AddonError::InvalidSetting {
                id: setting.id.chars().take(64).collect(),
                reason,
            });
        }
    }
    Ok(())
}

/// Effective values of `schema` for a request: project overrides, global values and defaults,
/// plus every stored secret (`secret` returns the stored value of a secret setting id).
pub fn resolve(
    schema: &[SettingContribution],
    global: Option<&StoredValues>,
    project: Option<&StoredValues>,
    secret: impl Fn(&str) -> Option<String>,
) -> Settings {
    let mut settings = Settings::new();
    for setting in schema {
        if setting.kind == SettingType::Secret {
            if let Some(value) = secret(&setting.id) {
                settings.insert(setting.id.clone(), Value::String(value));
            }
        } else if let Some(value) = setting.effective(global, project) {
            settings.insert(setting.id.clone(), value.clone());
        }
    }
    settings
}

/// Whether `text` may be stored as a `string` value.
pub fn valid_string(text: &str) -> bool {
    text.len() <= MAX_STRING && !text.chars().any(char::is_control)
}

/// Whether `text` may be stored as a secret.
pub fn valid_secret(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_SECRET && !text.chars().any(char::is_control)
}

fn invalid_text(text: &str, max: usize) -> bool {
    text.trim().is_empty() || text.len() > max || text.chars().any(char::is_control)
}
