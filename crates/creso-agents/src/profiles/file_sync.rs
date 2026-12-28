//! Changes `agents.json` without losing what another program wrote to it.
//!
//! The app holds the settings in memory and saves them through [`ProfilesFileSync`]; `cresocli`
//! changes the file directly with [`AgentProfilesConfig::edit_file`]. Both read the file again
//! right before writing, under the lock of [`with_settings_lock`], and merge their own change
//! into it, so changes by the other program and entries this build does not know stay.

use std::path::{Path, PathBuf};

use creso_core::{DiskStamp, with_settings_lock};
use serde_json::Value;
use tracing::warn;

use super::{AgentProfilesConfig, merge, storage};
use crate::AgentError;

/// Settings on disk that differ from what the app last knew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilesChange {
    /// What the app knew before: the base for merging the change into its settings.
    pub previous: AgentProfilesConfig,
    /// The settings now on disk.
    pub config: AgentProfilesConfig,
}

/// What [`ProfilesFileSync::check_disk`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfilesDiskCheck {
    /// The file is the app's own last write, unchanged, or gone: nothing to do.
    Unchanged,
    /// Another program changed the settings.
    Changed(Box<ProfilesChange>),
    /// Another program left a file that cannot be used, for this reason.
    NotApplied(String),
}

/// What [`ProfilesFileSync::write`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfilesWrite {
    /// The settings were saved as given.
    Saved,
    /// The settings were saved merged with a change by another program: apply it.
    Merged(Box<ProfilesChange>),
    /// Another program left a file that cannot be used, so nothing was written. The reason is
    /// set the first time this file is seen.
    HeldBack(Option<String>),
}

/// The settings the app last read from or wrote to its `agents.json`.
#[derive(Debug, Clone)]
pub struct ProfilesFileSync {
    path: PathBuf,
    known: AgentProfilesConfig,
    /// The stamp last looked at, so the app's own writes and one unusable file are seen once.
    checked_stamp: Option<DiskStamp>,
    /// The unusable file whose problem was already reported.
    reported_stamp: Option<DiskStamp>,
    /// Changes of the app are not in the file yet because it could not be used.
    held_back: bool,
    /// The unusable file found at launch was backed up and may be replaced; cleared once the
    /// file changes again.
    replace_unusable: bool,
}

/// A usable `agents.json`: the settings and the JSON they were read from.
struct Stored {
    config: AgentProfilesConfig,
    raw: Value,
}

impl ProfilesFileSync {
    /// Reads the settings at launch (blocking I/O), like [`AgentProfilesConfig::load_from`].
    pub fn load(path: PathBuf) -> (Self, AgentProfilesConfig) {
        let checked_stamp = DiskStamp::read(&path);
        let (config, replace_unusable) = AgentProfilesConfig::load_with_backup(&path);
        let sync = Self {
            path,
            known: config.clone(),
            checked_stamp,
            reported_stamp: None,
            held_back: false,
            replace_unusable,
        };
        (sync, config)
    }

    /// Saves the app's change to the settings (blocking I/O): what differs between `ours` and
    /// the settings last known goes into the file, everything else in it stays. A file that
    /// another program left unusable is not overwritten; once it is fixed,
    /// [`Self::check_disk`] reports it and the app saves its merged settings again.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] if saving fails; the file is then left as it was.
    pub fn write(&mut self, ours: &AgentProfilesConfig) -> Result<ProfilesWrite, AgentError> {
        let path = self.path.clone();
        with_settings_lock(&path, || self.write_locked(ours))
    }

    fn write_locked(&mut self, ours: &AgentProfilesConfig) -> Result<ProfilesWrite, AgentError> {
        let stamp = DiskStamp::read(&self.path);
        let next = match read(&self.path) {
            Ok(Some(stored)) => save_change(&self.path, &self.known, ours, stored)?,
            Err(err) if !self.replace_unusable => {
                warn!(%err, "agents.json cannot be used; leaving it as it is");
                let first = stamp.is_none() || stamp != self.reported_stamp;
                self.checked_stamp = stamp;
                self.reported_stamp = stamp;
                self.held_back = true;
                return Ok(ProfilesWrite::HeldBack(first.then(|| err.to_string())));
            }
            Ok(None) | Err(_) => {
                ours.save_to(&self.path)?;
                ours.clone()
            }
        };
        self.checked_stamp = DiskStamp::read(&self.path);
        self.replace_unusable = false;
        self.held_back = false;
        self.known = next.clone();
        if next == *ours {
            return Ok(ProfilesWrite::Saved);
        }
        Ok(ProfilesWrite::Merged(Box::new(ProfilesChange {
            previous: ours.clone(),
            config: next,
        })))
    }

    /// Reads the file after a change event (blocking I/O) and reports another program's change.
    /// The app's own last write, or a file already looked at, costs one `stat`.
    pub fn check_disk(&mut self) -> ProfilesDiskCheck {
        let stamp = DiskStamp::read(&self.path);
        if stamp.is_none() || stamp == self.checked_stamp {
            return ProfilesDiskCheck::Unchanged;
        }
        self.checked_stamp = stamp;
        self.replace_unusable = false;
        match read(&self.path) {
            // Held back changes are saved by applying the file, even one that was only restored.
            Ok(Some(stored)) if self.held_back || stored.config != self.known => {
                self.held_back = false;
                let previous = std::mem::replace(&mut self.known, stored.config.clone());
                ProfilesDiskCheck::Changed(Box::new(ProfilesChange {
                    previous,
                    config: stored.config,
                }))
            }
            Ok(_) => ProfilesDiskCheck::Unchanged,
            Err(err) => {
                warn!(%err, "Did not apply the changed agents.json");
                self.reported_stamp = stamp;
                ProfilesDiskCheck::NotApplied(err.to_string())
            }
        }
    }
}

impl AgentProfilesConfig {
    /// Reads the settings at `path` without writing, backing up, or falling back to defaults: a
    /// missing file has the default settings, any other unusable one is an error.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] when the file cannot be read or understood.
    pub fn load_checked(path: &Path) -> Result<Self, AgentError> {
        Ok(read(path)?.map_or_else(Self::default, |stored| stored.config))
    }

    /// Applies `change` to the settings in the file at `path` and saves them (blocking I/O).
    /// Everything `change` leaves alone stays as it is in the file. An error of `change` or an
    /// unusable file leaves the file untouched.
    ///
    /// # Errors
    ///
    /// The error of `change`, or an [`AgentError`] when the file cannot be read or written.
    pub fn edit_file<T, E: From<AgentError>>(
        path: &Path,
        change: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        with_settings_lock(path, || {
            let stored = read(path)?;
            let before = stored
                .as_ref()
                .map_or_else(Self::default, |stored| stored.config.clone());
            let mut after = before.clone();
            let answer = change(&mut after)?;
            if after == before {
                return Ok(answer);
            }
            match stored {
                Some(stored) => save_change(path, &before, &after, stored).map(drop)?,
                None => after.save_to(path)?,
            }
            Ok(answer)
        })
    }

    /// Merges two changes of `base` into one value: what `ours` left as in `base` comes from
    /// `theirs`, everything else from `ours`.
    #[must_use]
    pub fn merge_three_way(base: &Self, ours: &Self, theirs: &Self) -> Self {
        if ours == base || ours == theirs {
            return theirs.clone();
        }
        if theirs == base {
            return ours.clone();
        }
        let merged = theirs
            .to_json()
            .and_then(|raw| merge_into(raw, base, ours))
            .and_then(Self::from_json);
        match merged {
            Ok(mut config) => {
                config.ensure_defaults();
                config
            }
            Err(err) => {
                warn!(%err, "Could not merge agents.json; keeping the app's settings");
                ours.clone()
            }
        }
    }
}

/// `None` when there is no file yet.
fn read(path: &Path) -> Result<Option<Stored>, AgentError> {
    let Some(text) = storage::read_checked(path)? else {
        return Ok(None);
    };
    let raw: Value = serde_json::from_str(&text)?;
    let mut config = AgentProfilesConfig::from_json(raw.clone())?;
    config.ensure_defaults();
    Ok(Some(Stored { config, raw }))
}

/// Writes the change from `base` to `ours` into the `stored` file and returns its settings.
fn save_change(
    path: &Path,
    base: &AgentProfilesConfig,
    ours: &AgentProfilesConfig,
    stored: Stored,
) -> Result<AgentProfilesConfig, AgentError> {
    let Stored { config, mut raw } = stored;
    merge::fill_missing(&mut raw, &config.to_json()?);
    let merged = merge_into(raw, base, ours)?;
    let text = serde_json::to_string_pretty(&merged)?;
    // Reading it back first: a file that cannot be used must not replace one that can.
    let mut next = AgentProfilesConfig::from_json(merged)?;
    next.ensure_defaults();
    storage::write_atomically(path, text.as_bytes())?;
    Ok(next)
}

fn merge_into(
    theirs: Value,
    base: &AgentProfilesConfig,
    ours: &AgentProfilesConfig,
) -> Result<Value, AgentError> {
    let (base, ours) = (base.to_json()?, ours.to_json()?);
    Ok(merge::three_way(Some(&base), Some(&ours), Some(&theirs)).unwrap_or(theirs))
}

#[cfg(test)]
#[expect(
    clippy::indexing_slicing,
    reason = "a missing entry fails the test; JSON indexing never panics"
)]
mod tests;
