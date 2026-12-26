//! The saved profiles and their project assignments, read from and written to
//! `workspace-profiles.toml` in the config directory.
//!
//! A profile that cannot be read is left out without dropping the others, and an assignment to a
//! profile that no longer exists is dropped on load. A file that is not TOML or has an
//! unsupported version is an error: the caller keeps it untouched instead of overwriting it.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;
use tracing::warn;

use super::{ProfileSettings, deserialize_lenient};
use crate::{CoreError, atomic_write};

/// Current `workspace-profiles.toml` schema.
pub const PROFILES_SCHEMA_VERSION: u32 = 1;
/// File name inside the CresoEdit config directory.
pub const PROFILES_FILE_NAME: &str = "workspace-profiles.toml";
/// Longest profile name, in characters.
pub const MAX_PROFILE_NAME_CHARS: usize = 64;

/// Why a profile change was refused. Nothing changes in any case.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProfileError {
    /// The name is empty or only spaces.
    #[error("Enter a profile name.")]
    EmptyName,
    /// The name is longer than [`MAX_PROFILE_NAME_CHARS`].
    #[error("Profile names can have at most {MAX_PROFILE_NAME_CHARS} characters.")]
    NameTooLong,
    /// Another profile already has this name (ignoring case).
    #[error("A profile named “{0}” already exists.")]
    DuplicateName(String),
    /// No profile has this id (it was removed in the meantime).
    #[error("This profile no longer exists.")]
    NotFound,
}

/// One named setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceProfile {
    /// Stable id, used by project assignments.
    pub id: String,
    /// Name shown in Settings and Quick Open.
    pub name: String,
    /// What the profile restores.
    #[serde(default, deserialize_with = "deserialize_lenient")]
    pub settings: ProfileSettings,
}

/// All saved profiles and which project uses which.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceProfiles {
    /// Format version. Must equal [`PROFILES_SCHEMA_VERSION`].
    schema_version: u32,
    /// Profiles in the order they were created.
    #[serde(default, deserialize_with = "deserialize_profiles")]
    profiles: Vec<WorkspaceProfile>,
    /// Project folder → profile id.
    #[serde(default, deserialize_with = "deserialize_lenient")]
    assignments: BTreeMap<String, String>,
}

impl Default for WorkspaceProfiles {
    fn default() -> Self {
        Self {
            schema_version: PROFILES_SCHEMA_VERSION,
            profiles: Vec::new(),
            assignments: BTreeMap::new(),
        }
    }
}

impl WorkspaceProfiles {
    /// `~/Library/Application Support/cresoedit/workspace-profiles.toml` on macOS,
    /// `~/.config/cresoedit/workspace-profiles.toml` on Linux.
    #[must_use]
    pub fn default_path() -> PathBuf {
        crate::paths::app_support_dir().join(PROFILES_FILE_NAME)
    }

    /// The saved profiles in creation order.
    #[must_use]
    pub fn profiles(&self) -> &[WorkspaceProfile] {
        &self.profiles
    }

    /// The profile with `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&WorkspaceProfile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    /// The profile assigned to the project at `project`, if it still exists.
    #[must_use]
    pub fn assigned(&self, project: &Path) -> Option<&WorkspaceProfile> {
        let id = self.assignments.get(project_key(project)?)?;
        self.get(id)
    }

    /// Saves a new profile named `name` with `settings` and returns its id.
    ///
    /// # Errors
    ///
    /// [`ProfileError`] when the name is empty, too long, or taken.
    pub fn create(
        &mut self,
        name: &str,
        settings: ProfileSettings,
    ) -> Result<String, ProfileError> {
        let name = self.checked_name(name, None)?;
        let id = self.fresh_id();
        self.profiles.push(WorkspaceProfile {
            id: id.clone(),
            name,
            settings,
        });
        Ok(id)
    }

    /// Renames profile `id`.
    ///
    /// # Errors
    ///
    /// [`ProfileError`] when the profile is gone or the name is empty, too long, or taken.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), ProfileError> {
        let name = self.checked_name(name, Some(id))?;
        self.profile_mut(id)?.name = name;
        Ok(())
    }

    /// Replaces what profile `id` restores (the explicit "Update from current setup").
    ///
    /// # Errors
    ///
    /// [`ProfileError::NotFound`] when the profile is gone.
    pub fn update(&mut self, id: &str, settings: ProfileSettings) -> Result<(), ProfileError> {
        self.profile_mut(id)?.settings = settings;
        Ok(())
    }

    /// Removes profile `id` and every project assignment to it. Projects that used it keep
    /// their current setup.
    ///
    /// # Errors
    ///
    /// [`ProfileError::NotFound`] when the profile is gone.
    pub fn remove(&mut self, id: &str) -> Result<WorkspaceProfile, ProfileError> {
        let index = self
            .profiles
            .iter()
            .position(|profile| profile.id == id)
            .ok_or(ProfileError::NotFound)?;
        self.assignments.retain(|_, assigned| assigned != id);
        Ok(self.profiles.remove(index))
    }

    /// Assigns profile `id` to the project at `project`, or removes its assignment with `None`.
    /// Returns whether anything changed. A project path that is not valid UTF-8 cannot be
    /// stored and is left unassigned.
    ///
    /// # Errors
    ///
    /// [`ProfileError::NotFound`] when profile `id` does not exist.
    pub fn assign(&mut self, project: &Path, id: Option<&str>) -> Result<bool, ProfileError> {
        let Some(key) = project_key(project) else {
            return Ok(false);
        };
        match id {
            Some(id) => {
                if self.get(id).is_none() {
                    return Err(ProfileError::NotFound);
                }
                let previous = self.assignments.insert(key.to_owned(), id.to_owned());
                Ok(previous.as_deref() != Some(id))
            }
            None => Ok(self.assignments.remove(key).is_some()),
        }
    }

    /// Keeps the assignments of projects in a renamed folder. Returns whether any changed.
    pub fn follow_folder_move(&mut self, moved: &crate::FolderMove) -> bool {
        moved.apply_to_keys(&mut self.assignments)
    }

    /// Loads the profiles from `path`; no file yet means no profiles.
    ///
    /// # Errors
    ///
    /// [`CoreError`] when the file cannot be read, is not TOML, or has another version.
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        let raw = match fs::read(path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(err.into()),
        };
        let text = std::str::from_utf8(&raw)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let mut parsed: Self = toml::from_str(text)?;
        if parsed.schema_version != PROFILES_SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchema {
                found: parsed.schema_version,
                expected: PROFILES_SCHEMA_VERSION,
            });
        }
        parsed.sanitize();
        Ok(parsed)
    }

    /// Writes the profiles atomically to `path`.
    ///
    /// # Errors
    ///
    /// [`CoreError`] when creating the folder, serializing, or writing fails.
    pub fn save_to(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(self)?;
        atomic_write(path, serialized.as_bytes())?;
        Ok(())
    }

    /// Drops profiles with a repeated id, gives nameless or duplicate-named profiles a unique
    /// name, and drops assignments to profiles that do not exist.
    fn sanitize(&mut self) {
        let mut ids = HashSet::new();
        self.profiles.retain(|profile| {
            let keep = !profile.id.trim().is_empty() && ids.insert(profile.id.clone());
            if !keep {
                warn!(id = %profile.id, "Leaving a workspace profile with a repeated id out");
            }
            keep
        });
        for index in 0..self.profiles.len() {
            let Some(profile) = self.profiles.get(index) else {
                continue;
            };
            let id = profile.id.clone();
            let wanted = profile.name.trim().chars().take(MAX_PROFILE_NAME_CHARS);
            let wanted: String = wanted.collect();
            let base = if wanted.is_empty() {
                "Profile".to_owned()
            } else {
                wanted
            };
            let name = self.unique_name(&base, &id);
            if let Some(profile) = self.profiles.get_mut(index) {
                profile.name = name;
            }
        }
        let profiles = &self.profiles;
        self.assignments
            .retain(|_, id| profiles.iter().any(|profile| &profile.id == id));
    }

    /// `base`, or `base 2`, `base 3`, … when an earlier profile than `id` already uses it.
    fn unique_name(&self, base: &str, id: &str) -> String {
        let earlier: Vec<&str> = self
            .profiles
            .iter()
            .take_while(|profile| profile.id != id)
            .map(|profile| profile.name.as_str())
            .collect();
        let taken = |name: &str| earlier.iter().any(|other| same_name(other, name));
        if !taken(base) {
            return base.to_owned();
        }
        // One of the first `earlier.len() + 1` suffixes is always free.
        (2..=earlier.len() + 2)
            .map(|n| format!("{base} {n}"))
            .find(|name| !taken(name))
            .unwrap_or_else(|| base.to_owned())
    }

    fn profile_mut(&mut self, id: &str) -> Result<&mut WorkspaceProfile, ProfileError> {
        self.profiles
            .iter_mut()
            .find(|profile| profile.id == id)
            .ok_or(ProfileError::NotFound)
    }

    /// `name` trimmed, when it is usable for profile `own` (`None` for a new profile).
    fn checked_name(&self, name: &str, own: Option<&str>) -> Result<String, ProfileError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ProfileError::EmptyName);
        }
        if name.chars().count() > MAX_PROFILE_NAME_CHARS {
            return Err(ProfileError::NameTooLong);
        }
        let taken = self
            .profiles
            .iter()
            .any(|profile| Some(profile.id.as_str()) != own && same_name(&profile.name, name));
        if taken {
            return Err(ProfileError::DuplicateName(name.to_owned()));
        }
        Ok(name.to_owned())
    }

    /// A new id that no profile had before (time based plus a counter for this run), so a stale
    /// reference to a removed profile never points at a newer one.
    fn fresh_id(&self) -> String {
        static CREATED: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        loop {
            let count = CREATED.fetch_add(1, Ordering::Relaxed);
            let id = format!("p{nanos:x}-{count}");
            if self.get(&id).is_none() {
                return id;
            }
        }
    }
}

/// Whether two profile names count as the same (ignoring case).
fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The stored key of a project folder; `None` when it is not valid UTF-8.
fn project_key(project: &Path) -> Option<&str> {
    project.to_str()
}

/// Reads the profiles one by one, leaving out each one that does not parse.
fn deserialize_profiles<'de, D>(deserializer: D) -> Result<Vec<WorkspaceProfile>, D::Error>
where
    D: Deserializer<'de>,
{
    let values = Vec::<toml::Value>::deserialize(deserializer)?;
    Ok(values
        .into_iter()
        .filter_map(|value| {
            value
                .try_into()
                .map_err(|err| warn!(%err, "Leaving an unreadable workspace profile out"))
                .ok()
        })
        .collect())
}

#[cfg(test)]
mod tests;
