//! Keeps `config.toml` and the running app in step when another program edits the file.
//!
//! [`ConfigFileSync`] remembers the settings it last saw on disk and their [`DiskStamp`]. A save
//! whose file changed since then keeps the other program's changes (a three-way merge, see
//! [`merge_three_way`]); a file event whose stamp is CresoEdit's own write is ignored, so saving
//! never triggers a reload loop.

use std::path::PathBuf;

use toml::{Table, Value};
use tracing::warn;

use super::{AppConfig, ConfigNotice, LoadedConfig};
use crate::{CoreError, DiskStamp, with_settings_lock};

/// Settings on disk that differ from what the app last knew.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigChange {
    /// What the app knew before: the base for merging the change into each window.
    pub previous: AppConfig,
    /// The settings now on disk, with the notice for values that were ignored.
    pub loaded: LoadedConfig,
}

/// What [`ConfigFileSync::check_disk`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum DiskCheck {
    /// The file is CresoEdit's own last write, unchanged, or gone: nothing to do.
    Unchanged,
    /// Another program changed the settings.
    Changed(Box<ConfigChange>),
    /// Another program left a file that cannot be used; the current settings stay.
    NotApplied(ConfigNotice),
}

/// What [`ConfigFileSync::write`] did.
#[derive(Debug, Clone, PartialEq)]
pub enum WriteOutcome {
    /// The settings were saved as given.
    Saved,
    /// The settings were saved merged with an external edit, or the edit had values that
    /// could not be used: apply the change (with its notice).
    Merged(Box<ConfigChange>),
    /// Another program left a file that cannot be read, so nothing was written: the user's text
    /// wins. The notice is set the first time this file is seen.
    HeldBack(Option<ConfigNotice>),
}

/// The settings CresoEdit last wrote or read at `path`, for telling its own writes apart from
/// other programs' edits.
#[derive(Debug, Clone)]
pub struct ConfigFileSync {
    path: PathBuf,
    /// The settings last known to be on disk.
    known: AppConfig,
    /// The stamp of the file that held [`Self::known`] (`None` until the first check or write).
    known_stamp: Option<DiskStamp>,
    /// The stamp last looked at, so one unusable file is reported once.
    checked_stamp: Option<DiskStamp>,
    /// The unreadable file found at launch was backed up and may be replaced; cleared once
    /// the file changes again.
    replace_unreadable: bool,
}

impl ConfigFileSync {
    /// Starts from `loaded`, the settings read from `path` at launch. `replace_unreadable` is set
    /// when the file at launch could not be used and was backed up ([`ConfigNotice::Reset`]), so
    /// the first save may replace it.
    #[must_use]
    pub fn new(path: PathBuf, loaded: &AppConfig, replace_unreadable: bool) -> Self {
        Self {
            path,
            known: loaded.normalized(),
            known_stamp: None,
            checked_stamp: None,
            replace_unreadable,
        }
    }

    /// Saves `ours` (blocking I/O). When another program changed the file since CresoEdit last
    /// read or wrote it, its changes are merged in: a setting the app did not change takes the
    /// file's value. A file that another program left unreadable is not overwritten; once it is
    /// fixed, [`Self::check_disk`] reports it and the app saves its merged settings again.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if saving fails; the file is then left as it was.
    pub fn write(&mut self, ours: &AppConfig) -> Result<WriteOutcome, CoreError> {
        let path = self.path.clone();
        with_settings_lock(&path, || self.write_locked(ours))
    }

    fn write_locked(&mut self, ours: &AppConfig) -> Result<WriteOutcome, CoreError> {
        let ours = ours.normalized();
        let stamp = DiskStamp::read(&self.path);
        let mut notice = None;
        let next = if stamp.is_some() && stamp != self.known_stamp {
            match AppConfig::load_checked(&self.path) {
                Ok(theirs) => {
                    if stamp != self.checked_stamp {
                        notice = theirs.notice;
                    }
                    merge_three_way(&self.known, &ours, &theirs.config.normalized())
                }
                Err(err) if !self.replace_unreadable => {
                    warn!(?err, "config.toml cannot be read; leaving it as it is");
                    let first = stamp != self.checked_stamp;
                    self.checked_stamp = stamp;
                    return Ok(WriteOutcome::HeldBack(first.then(|| {
                        ConfigNotice::NotApplied {
                            reason: ConfigNotice::reason(&err),
                        }
                    })));
                }
                Err(_) => ours.clone(),
            }
        } else {
            ours.clone()
        };
        next.save_to(&self.path)?;
        let stamp = DiskStamp::read(&self.path);
        self.known_stamp = stamp;
        self.checked_stamp = stamp;
        self.replace_unreadable = false;
        self.known = next.clone();
        if next == ours && notice.is_none() {
            return Ok(WriteOutcome::Saved);
        }
        Ok(WriteOutcome::Merged(Box::new(ConfigChange {
            previous: ours,
            loaded: LoadedConfig {
                config: next,
                notice,
                first_start: false,
            },
        })))
    }

    /// Reads the file after a change event (blocking I/O) and reports another program's edit.
    /// The stamp of CresoEdit's own last write, or of a file already looked at, costs one `stat`.
    pub fn check_disk(&mut self) -> DiskCheck {
        let stamp = DiskStamp::read(&self.path);
        if stamp.is_none() || stamp == self.checked_stamp {
            return DiskCheck::Unchanged;
        }
        self.checked_stamp = stamp;
        self.replace_unreadable = false;
        match AppConfig::reload(&self.path) {
            Ok(loaded) => {
                self.known_stamp = stamp;
                let config = loaded.config.normalized();
                if config == self.known && loaded.notice.is_none() {
                    return DiskCheck::Unchanged;
                }
                let previous = std::mem::replace(&mut self.known, config.clone());
                DiskCheck::Changed(Box::new(ConfigChange {
                    previous,
                    loaded: LoadedConfig {
                        config,
                        notice: loaded.notice,
                        first_start: false,
                    },
                }))
            }
            Err(notice) => DiskCheck::NotApplied(notice),
        }
    }
}

/// Merges two edits of `base` into one settings value.
///
/// Every setting that `ours` left as in `base` takes the value from `theirs`, every other
/// setting keeps `ours`. Tables (`[git]`, `keybindings`) merge key by key;
/// lists and single values are replaced as a whole.
#[must_use]
pub fn merge_three_way(base: &AppConfig, ours: &AppConfig, theirs: &AppConfig) -> AppConfig {
    if ours == base || ours == theirs {
        return theirs.clone();
    }
    if theirs == base {
        return ours.clone();
    }
    let tables = (
        Table::try_from(base),
        Table::try_from(ours),
        Table::try_from(theirs),
    );
    let (Ok(base_table), Ok(ours_table), Ok(theirs_table)) = tables else {
        warn!("Could not compare config.toml versions; keeping the app's settings");
        return ours.clone();
    };
    let merged = merge_tables(&base_table, &ours_table, &theirs_table);
    match Value::Table(merged).try_into::<AppConfig>() {
        Ok(mut config) => {
            // Read once at launch and never written (see `migrate_legacy_values`).
            config
                .github_stars_hidden
                .clone_from(&ours.github_stars_hidden);
            config
        }
        Err(err) => {
            warn!(
                ?err,
                "Merged config.toml did not read back; keeping the app's settings"
            );
            ours.clone()
        }
    }
}

fn merge_tables(base: &Table, ours: &Table, theirs: &Table) -> Table {
    let mut merged = Table::new();
    let keys = ours.keys().chain(theirs.keys()).chain(base.keys());
    for key in keys {
        if merged.contains_key(key) {
            continue;
        }
        let value = merge_value(base.get(key), ours.get(key), theirs.get(key));
        if let Some(value) = value {
            merged.insert(key.clone(), value);
        }
    }
    merged
}

fn merge_value(
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
) -> Option<Value> {
    // A table left out because it is empty (`skip_serializing_if`) still merges key by key.
    let any_table = [base, ours, theirs]
        .into_iter()
        .any(|value| matches!(value, Some(Value::Table(_))));
    if any_table
        && let (Some(base), Some(ours), Some(theirs)) = (table(base), table(ours), table(theirs))
    {
        let merged = merge_tables(&base, &ours, &theirs);
        // An empty result may stand for a removed optional section: keep the side's own value.
        if !merged.is_empty() {
            return Some(Value::Table(merged));
        }
    }
    if ours == base { theirs } else { ours }.cloned()
}

/// `value` as a table, with a missing value as an empty one; `None` for any other value.
fn table(value: Option<&Value>) -> Option<Table> {
    match value {
        None => Some(Table::new()),
        Some(Value::Table(table)) => Some(table.clone()),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests;
