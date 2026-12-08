use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tracing::warn;

use super::{AppConfig, CONFIG_FILE_NAME, SCHEMA_VERSION};
use crate::{CoreError, atomic_write};

impl AppConfig {
    /// Returns the default platform path (`~/Library/Application Support/cresoedit/config.toml` on macOS).
    pub fn default_config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(CONFIG_FILE_NAME)
    }

    /// Loads configuration from `path`, returning defaults if the file does not exist yet.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if reading or parsing an existing file fails, or if
    /// [`Self::schema_version`] is not [`SCHEMA_VERSION`].
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        let mut parsed: Self = toml::from_str(&raw)?;
        // A second, cheap pass: `extra_keybindings` is not a field (see `keybindings`).
        let extra = super::keybindings::ExtraKeys::read(&raw);
        super::keybindings::merge_extra(&mut parsed.keybindings, extra);
        if parsed.schema_version != SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchema {
                found: parsed.schema_version,
                expected: SCHEMA_VERSION,
            });
        }
        parsed.clamp_values();
        Ok(parsed)
    }

    /// Loads the default config file, backing up a corrupt file and using defaults on error.
    pub fn load_default_or_default() -> Self {
        Self::load_or_default(&Self::default_config_path())
    }

    /// Loads `path`, preserving an unreadable file beside it and returning defaults on error.
    pub fn load_or_default(path: &Path) -> Self {
        match Self::load(path) {
            Ok(config) => config,
            Err(err) => {
                if path.is_file()
                    && let Err(backup_err) = preserve_unreadable(path, "config-recovery")
                {
                    warn!(
                        path = %path.display(),
                        ?backup_err,
                        "Failed to preserve unreadable config.toml"
                    );
                }
                warn!(path = %path.display(), ?err, "Failed to load config.toml, using defaults");
                Self::default()
            }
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
        let mut normalized = self.clone();
        normalized.schema_version = SCHEMA_VERSION;
        normalized.clamp_values();
        let serialized = normalized.render_toml()?;
        atomic_write(path, serialized.as_bytes())?;
        Ok(())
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

/// Copies an unreadable settings file beside itself so the next save can replace it safely.
fn preserve_unreadable(path: &Path, prefix: &str) -> Result<(), CoreError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let raw = fs::read(path)?;
    let mut backup = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".toml")
        .tempfile_in(parent)?;
    backup.write_all(&raw)?;
    backup.as_file().sync_all()?;
    let (_, backup_path) = backup.keep().map_err(|err| err.error)?;
    warn!(path = %backup_path.display(), "Preserved unreadable config file");
    Ok(())
}
