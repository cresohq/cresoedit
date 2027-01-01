use std::fs;
use std::path::{Path, PathBuf};
use tracing::warn;

use super::{AppConfig, CONFIG_FILE_NAME, ConfigNotice, LoadedConfig, SCHEMA_VERSION};
use crate::sharing::keep_copy;
use crate::{CoreError, atomic_write};

impl AppConfig {
    /// Returns the default platform path (`~/Library/Application Support/cresoedit/config.toml` on macOS).
    pub fn default_config_path() -> PathBuf {
        crate::paths::config_base()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(CONFIG_FILE_NAME)
    }

    /// [`Self::load_checked`] without the notice, for tests.
    #[cfg(test)]
    pub(crate) fn load(path: &Path) -> Result<Self, CoreError> {
        Self::load_checked(path).map(|loaded| loaded.config)
    }

    /// Loads configuration from `path`, returning defaults if the file does not exist yet. A value
    /// this version cannot use (unknown variant, wrong type) falls back to its default while every
    /// other setting is kept; [`LoadedConfig::notice`] names those keys.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if reading an existing file fails, it is not TOML, or its
    /// [`Self::schema_version`] is not [`SCHEMA_VERSION`].
    pub fn load_checked(path: &Path) -> Result<LoadedConfig, CoreError> {
        if !path.exists() {
            return Ok(LoadedConfig {
                config: Self::default(),
                notice: None,
                first_start: true,
            });
        }
        let raw = fs::read_to_string(path)?;
        let mut table: toml::Table = toml::from_str(&raw)?;
        // Read apart: `extra_keybindings` is not a field (see `keybindings`).
        let extra = super::keybindings::read_extra(table.remove("extra_keybindings"));
        let (mut parsed, ignored) = if let Ok(parsed) = toml::Value::Table(table.clone()).try_into()
        {
            (parsed, Vec::new())
        } else {
            // Only a file with an invalid value pays for the slower, value-by-value read.
            if let Some(found) = table
                .get("schema_version")
                .and_then(toml::Value::as_integer)
                .and_then(|found| u32::try_from(found).ok())
            {
                check_schema(found)?;
            }
            super::recovery::salvage(table)
        };
        super::keybindings::merge_extra(&mut parsed.keybindings, extra);
        check_schema(parsed.schema_version)?;
        parsed.clamp_values();
        if !ignored.is_empty() {
            warn!(path = %path.display(), ?ignored, "Ignored invalid values in config.toml");
        }
        Ok(LoadedConfig {
            config: parsed,
            notice: (!ignored.is_empty()).then_some(ConfigNotice::IgnoredKeys(ignored)),
            first_start: false,
        })
    }

    /// Reads `path` after the user saved it in the editor. A file that cannot be used at all
    /// returns [`ConfigNotice::NotApplied`], so the current settings stay.
    ///
    /// # Errors
    ///
    /// Returns the notice to show when the file is unreadable, not TOML, or has an
    /// unsupported [`Self::schema_version`].
    pub fn reload(path: &Path) -> Result<LoadedConfig, ConfigNotice> {
        Self::load_checked(path).map_err(|err| {
            warn!(path = %path.display(), ?err, "Did not apply the saved config.toml");
            ConfigNotice::NotApplied {
                reason: ConfigNotice::reason(&err),
            }
        })
    }

    /// Loads the default config file, backing up an unusable file and using defaults then.
    pub fn load_default_or_default() -> LoadedConfig {
        Self::load_or_default(&Self::default_config_path())
    }

    /// Loads `path`. A file that cannot be used at all is copied beside itself once and
    /// replaced by defaults, with a [`ConfigNotice::Reset`] that names the copy.
    pub fn load_or_default(path: &Path) -> LoadedConfig {
        match Self::load_checked(path) {
            Ok(loaded) => loaded,
            Err(err) => {
                let backup = if path.is_file() {
                    fs::read(path)
                        .and_then(|raw| keep_copy(path, "config-recovery", ".toml", &raw))
                        .inspect_err(|backup_err| {
                            warn!(
                                path = %path.display(),
                                ?backup_err,
                                "Failed to preserve unreadable config.toml"
                            );
                        })
                        .ok()
                } else {
                    None
                };
                warn!(path = %path.display(), ?err, "Failed to load config.toml, using defaults");
                LoadedConfig {
                    config: Self::of_a_file(),
                    notice: Some(ConfigNotice::Reset {
                        reason: ConfigNotice::reason(&err),
                        backup,
                    }),
                    first_start: false,
                }
            }
        }
    }

    /// The defaults where a file exists but says nothing usable: what only new setups start with
    /// is off.
    pub(super) fn of_a_file() -> Self {
        Self {
            remote: crate::RemoteAccessConfig::unnamed(),
            ..Self::default()
        }
    }

    /// Persists the configuration atomically to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if directory creation, serialization, or atomic writing fails.
    pub fn save_to(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = self.normalized().render_toml()?;
        atomic_write(path, serialized.as_bytes())?;
        Ok(())
    }

    /// A copy as [`Self::save_to`] writes it: current schema version, values clamped to range.
    #[must_use]
    pub fn normalized(&self) -> Self {
        let mut normalized = self.clone();
        normalized.schema_version = SCHEMA_VERSION;
        normalized.clamp_values();
        normalized
    }

    /// Persists the configuration atomically to [`Self::default_config_path`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if saving fails.
    pub fn save_default(&self) -> Result<(), CoreError> {
        self.save_to(&Self::default_config_path())
    }
}

const fn check_schema(found: u32) -> Result<(), CoreError> {
    if found == SCHEMA_VERSION {
        Ok(())
    } else {
        Err(CoreError::UnsupportedSchema {
            found,
            expected: SCHEMA_VERSION,
        })
    }
}
