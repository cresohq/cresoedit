//! The user's own templates, shared by every project (`templates.json` in the Pilot folder).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{EnvTemplate, builtin_templates, is_builtin};
use crate::settings::EnvVar;
use crate::store::{StoreError, read_json, write_json};

const TEMPLATES_FILE: &str = "templates.json";
/// Prefix of user template ids (built-in ids never have it).
const USER_ID_PREFIX: &str = "user-";

/// Serializes read-modify-write of the templates file (several windows edit it).
static TEMPLATES_LOCK: Mutex<()> = Mutex::new(());

/// Why a template change was refused.
#[derive(Debug, Error)]
pub enum TemplateError {
    /// Reading or writing the file failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Built-in templates cannot be changed or deleted.
    #[error("built-in templates cannot be changed; save a copy under a new name")]
    BuiltIn,
    /// No user template has this id.
    #[error("the template no longer exists")]
    NotFound,
    /// Another template already has this name.
    #[error("a template named \"{0}\" already exists")]
    NameTaken(String),
    /// The name is empty.
    #[error("the template needs a name")]
    EmptyName,
}

/// A change to the user's templates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateOp {
    /// Saves `env` as a new template called `name`.
    SaveAs {
        /// Template name.
        name: String,
        /// Variables.
        env: Vec<EnvVar>,
    },
    /// Replaces the variables of the user template `id`.
    Overwrite {
        /// Template id.
        id: String,
        /// New variables.
        env: Vec<EnvVar>,
    },
    /// Renames the user template `id`.
    Rename {
        /// Template id.
        id: String,
        /// New name.
        name: String,
    },
    /// Deletes the user template `id`.
    Delete {
        /// Template id.
        id: String,
    },
}

/// The user's own templates (global, for every project).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserTemplates {
    /// Templates in the order they were saved.
    pub templates: Vec<EnvTemplate>,
    /// Number of the newest template id. Only grows, so the id of a deleted template is never
    /// given to a new one (a project still linked to it would otherwise pick up its variables).
    pub next_seq: u64,
}

impl UserTemplates {
    /// Default location: `templates.json` in the app's Pilot folder (next to the project
    /// folders of [`crate::PilotStore`]).
    pub fn default_path() -> PathBuf {
        creso_core::paths::pilot_dir().join(TEMPLATES_FILE)
    }

    /// Loads the templates at `path` (none when the file is missing).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load(path: &Path) -> Result<Self, StoreError> {
        Ok(read_json(path)?.unwrap_or_default())
    }

    /// Saves the templates to `path` atomically.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn save(&self, path: &Path) -> Result<(), StoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(StoreError::from)?;
        }
        write_json(path, self)
    }

    /// Re-reads `path`, applies `op`, and saves, one change at a time. Returns the templates
    /// after the change and, for [`TemplateOp::SaveAs`], the new template's id.
    ///
    /// # Errors
    ///
    /// Returns [`TemplateError`] when the change is refused or the file cannot be accessed.
    pub fn update(path: &Path, op: TemplateOp) -> Result<(Self, Option<String>), TemplateError> {
        let _guard = TEMPLATES_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut templates = Self::load(path)?;
        let id = templates.apply(op)?;
        templates.save(path)?;
        Ok((templates, id))
    }

    /// Applies `op` in memory; returns the new id for [`TemplateOp::SaveAs`].
    ///
    /// # Errors
    ///
    /// Returns [`TemplateError`] for built-in or missing ids and empty or taken names.
    pub fn apply(&mut self, op: TemplateOp) -> Result<Option<String>, TemplateError> {
        match op {
            TemplateOp::SaveAs { name, env } => {
                let name = self.free_name(&name, None)?;
                let id = self.new_id(&name);
                self.templates.push(EnvTemplate {
                    id: id.clone(),
                    name,
                    env,
                });
                Ok(Some(id))
            }
            TemplateOp::Overwrite { id, env } => {
                self.own_mut(&id)?.env = env;
                Ok(None)
            }
            TemplateOp::Rename { id, name } => {
                self.own_mut(&id)?;
                let name = self.free_name(&name, Some(&id))?;
                self.own_mut(&id)?.name = name;
                Ok(None)
            }
            TemplateOp::Delete { id } => {
                self.own_mut(&id)?;
                self.templates.retain(|template| template.id != id);
                Ok(None)
            }
        }
    }

    /// The user template `id`, refusing built-in ids.
    fn own_mut(&mut self, id: &str) -> Result<&mut EnvTemplate, TemplateError> {
        if is_builtin(id) {
            return Err(TemplateError::BuiltIn);
        }
        self.templates
            .iter_mut()
            .find(|template| template.id == id)
            .ok_or(TemplateError::NotFound)
    }

    /// The trimmed `name` when no other template (built-in or own, except `except_id`) uses it.
    fn free_name(&self, name: &str, except_id: Option<&str>) -> Result<String, TemplateError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(TemplateError::EmptyName);
        }
        let taken = builtin_templates()
            .iter()
            .chain(self.templates.iter())
            .filter(|template| Some(template.id.as_str()) != except_id)
            .any(|template| template.name.trim().eq_ignore_ascii_case(name));
        if taken {
            return Err(TemplateError::NameTaken(name.to_owned()));
        }
        Ok(name.to_owned())
    }

    /// A new id from `name` that was never used before, e.g. `user-my-rust-3`.
    fn new_id(&mut self, name: &str) -> String {
        let mut slug = String::new();
        for c in name.chars() {
            if c.is_ascii_alphanumeric() {
                slug.push(c.to_ascii_lowercase());
            } else if !slug.ends_with('-') && !slug.is_empty() {
                slug.push('-');
            }
        }
        let slug = slug.trim_end_matches('-');
        let base = format!(
            "{USER_ID_PREFIX}{}",
            if slug.is_empty() { "template" } else { slug }
        );
        let mut id = String::new();
        // Ids from older files may already use a number: at most `len` of them are taken.
        for _ in 0..=self.templates.len() {
            self.next_seq = self.next_seq.saturating_add(1);
            id = format!("{base}-{}", self.next_seq);
            if !self.templates.iter().any(|template| template.id == id) {
                break;
            }
        }
        id
    }
}

#[cfg(test)]
mod tests;
