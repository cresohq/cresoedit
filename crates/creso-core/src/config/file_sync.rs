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
use crate::{CoreError, DiskStamp};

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
}

impl ConfigFileSync {
    /// Starts from `loaded`, the settings read from `path` at launch.
    #[must_use]
    pub fn new(path: PathBuf, loaded: &AppConfig) -> Self {
        Self {
            path,
            known: loaded.normalized(),
            known_stamp: None,
            checked_stamp: None,
        }
    }

    /// Saves `ours` (blocking I/O). When another program changed the file since CresoEdit last
    /// read or wrote it, its changes are merged in: a setting the app did not change takes the
    /// file's value. Returns the change to apply when the saved settings differ from `ours`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if saving fails; the file is then left as it was.
    pub fn write(&mut self, ours: &AppConfig) -> Result<Option<ConfigChange>, CoreError> {
        let ours = ours.normalized();
        let stamp = DiskStamp::read(&self.path);
        let next = if stamp.is_some() && stamp != self.known_stamp {
            match AppConfig::load_checked(&self.path) {
                Ok(theirs) => merge_three_way(&self.known, &ours, &theirs.config.normalized()),
                Err(err) => {
                    warn!(
                        ?err,
                        "config.toml changed on disk and cannot be read; replacing it"
                    );
                    ours.clone()
                }
            }
        } else {
            ours.clone()
        };
        next.save_to(&self.path)?;
        let stamp = DiskStamp::read(&self.path);
        self.known_stamp = stamp;
        self.checked_stamp = stamp;
        self.known = next.clone();
        Ok((next != ours).then(|| ConfigChange {
            previous: ours,
            loaded: LoadedConfig {
                config: next,
                notice: None,
            },
        }))
    }

    /// Reads the file after a change event (blocking I/O) and reports another program's edit.
    /// The stamp of CresoEdit's own last write, or of a file already looked at, costs one `stat`.
    pub fn check_disk(&mut self) -> DiskCheck {
        let stamp = DiskStamp::read(&self.path);
        if stamp.is_none() || stamp == self.checked_stamp {
            return DiskCheck::Unchanged;
        }
        self.checked_stamp = stamp;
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
