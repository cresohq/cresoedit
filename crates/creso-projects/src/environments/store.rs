//! Per-project storage of environments in the app's data directory.
//!
//! Each project gets its own folder (`environments/<name>-<hash>/`):
//! - `environments.json`: names, colors, variable names, non-secret values, targets and the last
//!   selection;
//! - `secrets.json`: the secret values, readable only by the user (`0600`, folder `0700`),
//!   written only when there are secrets.
//!
//! Nothing is written into the project, so definitions are never committed.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use creso_core::private_file;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::model::{EnvVar, Environment, EnvironmentError, EnvironmentSet, LaunchTargets};

const DIR_NAME: &str = "environments";
const DEFINITIONS_FILE: &str = "environments.json";
const SECRETS_FILE: &str = "secrets.json";
const FORMAT_VERSION: u32 = 1;

/// Errors from loading or saving environments.
#[derive(Debug, Error)]
pub enum StoreError {
    /// A file could not be read or written.
    #[error("environment storage I/O error: {0}")]
    Io(#[from] io::Error),
    /// A stored file is not valid JSON in the expected shape.
    #[error("invalid environment file: {0}")]
    Parse(#[from] serde_json::Error),
    /// The environments are invalid.
    #[error(transparent)]
    Invalid(#[from] EnvironmentError),
}

/// Handle to one project's environment folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentStore {
    dir: PathBuf,
}

#[derive(Serialize, Deserialize, Default)]
struct DefinitionsFile {
    #[serde(default)]
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<String>,
    #[serde(default)]
    environments: Vec<StoredEnvironment>,
}

#[derive(Serialize, Deserialize)]
struct StoredEnvironment {
    id: String,
    name: String,
    color: String,
    #[serde(default)]
    vars: Vec<StoredVar>,
    #[serde(default = "default_true")]
    terminals: bool,
    #[serde(default = "default_true")]
    tasks: bool,
    #[serde(default)]
    agents: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredVar {
    key: String,
    /// Absent for secrets: their values live in the secrets file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    secret: bool,
}

/// `environment id → variable name → secret value`.
type SecretsFile = BTreeMap<String, BTreeMap<String, String>>;

const fn default_true() -> bool {
    true
}

impl EnvironmentStore {
    /// Folder with the environments of every project, in the app's data directory.
    #[must_use]
    pub fn default_base() -> PathBuf {
        creso_core::paths::app_data_dir().join(DIR_NAME)
    }

    /// Store for `project` in the app's data directory.
    pub fn for_project(project: &Path) -> Self {
        Self::in_base(&Self::default_base(), project)
    }

    /// Store for `project` under `base` (tests).
    pub fn in_base(base: &Path, project: &Path) -> Self {
        Self {
            dir: base.join(creso_core::paths::project_folder_name(project)),
        }
    }

    /// Moves the environments (with their secrets) of a project whose folder was renamed from the store `from`
    /// to this one. Returns whether there was anything to move. Blocking.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the folder cannot be moved.
    pub fn take_over(&self, from: &Self) -> Result<bool, StoreError> {
        Ok(creso_core::move_stored_data(&from.dir, &self.dir)?)
    }

    /// The project's environment folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn definitions_path(&self) -> PathBuf {
        self.dir.join(DEFINITIONS_FILE)
    }

    fn secrets_path(&self) -> PathBuf {
        self.dir.join(SECRETS_FILE)
    }

    /// Loads the project's environments; nothing stored yet means an empty set.
    ///
    /// A stored selection that no longer exists falls back to the inherited variables.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when a file exists but cannot be read or parsed.
    pub fn load(&self) -> Result<EnvironmentSet, StoreError> {
        let Some(text) = private_file::read(&self.definitions_path())? else {
            return Ok(EnvironmentSet::default());
        };
        let file: DefinitionsFile = serde_json::from_str(&text)?;
        let secrets: SecretsFile = match private_file::read(&self.secrets_path())? {
            Some(text) => serde_json::from_str(&text)?,
            None => SecretsFile::new(),
        };
        let environments = file
            .environments
            .into_iter()
            .map(|stored| {
                let env_secrets = secrets.get(&stored.id);
                Environment {
                    vars: stored
                        .vars
                        .into_iter()
                        .map(|var| {
                            let value = if var.secret {
                                env_secrets
                                    .and_then(|values| values.get(&var.key))
                                    .cloned()
                                    .unwrap_or_default()
                            } else {
                                var.value.unwrap_or_default()
                            };
                            EnvVar {
                                key: var.key,
                                value,
                                secret: var.secret,
                            }
                        })
                        .collect(),
                    id: stored.id,
                    name: stored.name,
                    color: stored.color,
                    targets: LaunchTargets {
                        terminals: stored.terminals,
                        tasks: stored.tasks,
                        agents: stored.agents,
                    },
                }
            })
            .collect();
        let mut set = EnvironmentSet {
            environments,
            active: None,
        };
        if let Some(active) = file.active.filter(|id| set.get(id).is_some()) {
            set.active = Some(active);
        }
        Ok(set)
    }

    /// Writes `set`: definitions without secret values, and secret values into the owner-only
    /// secrets file (removed when there are none).
    ///
    /// # Errors
    ///
    /// [`StoreError::Invalid`] when the set does not validate, or [`StoreError::Io`] /
    /// [`StoreError::Parse`] when writing fails.
    pub fn save(&self, set: &EnvironmentSet) -> Result<(), StoreError> {
        set.validate()?;
        let mut secrets = SecretsFile::new();
        let file = DefinitionsFile {
            version: FORMAT_VERSION,
            active: set.active.clone(),
            environments: set
                .environments
                .iter()
                .map(|env| {
                    for var in env.vars.iter().filter(|var| var.secret) {
                        secrets
                            .entry(env.id.clone())
                            .or_default()
                            .insert(var.key.clone(), var.value.clone());
                    }
                    StoredEnvironment {
                        id: env.id.clone(),
                        name: env.name.clone(),
                        color: env.color.clone(),
                        vars: env
                            .vars
                            .iter()
                            .map(|var| StoredVar {
                                key: var.key.clone(),
                                value: (!var.secret).then(|| var.value.clone()),
                                secret: var.secret,
                            })
                            .collect(),
                        terminals: env.targets.terminals,
                        tasks: env.targets.tasks,
                        agents: env.targets.agents,
                    }
                })
                .collect(),
        };
        // Secrets first: a crash in between leaves the old definitions with new secrets, never
        // definitions that point at secrets that were not written.
        if secrets.is_empty() {
            private_file::remove(&self.secrets_path())?;
        } else {
            private_file::write(
                &self.dir,
                SECRETS_FILE,
                &serde_json::to_vec_pretty(&secrets)?,
            )?;
        }
        private_file::write(
            &self.dir,
            DEFINITIONS_FILE,
            &serde_json::to_vec_pretty(&file)?,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
