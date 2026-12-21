//! The last star counts on disk, so showing the badge again does not ask GitHub every time.
//!
//! CresoEdit stops this program whenever the badge is hidden. Without this file, every switch
//! back to a project would read the count again instead of every ten minutes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::remote::GithubRepo;
use crate::tracker::StarTracker;

/// Largest cache file read.
const MAX_FILE: u64 = 64 * 1024;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Entry {
    stars: u64,
    /// Seconds since the Unix epoch.
    fetched: u64,
}

/// `$XDG_CACHE_HOME/creso-github-stars/counts.json`, the platform's cache folder below
/// `$HOME`, or `%LOCALAPPDATA%` on Windows.
pub(crate) fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            #[cfg(windows)]
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                return Some(PathBuf::from(local));
            }
            let home = PathBuf::from(std::env::var_os("HOME")?);
            Some(if cfg!(target_os = "macos") {
                home.join("Library/Caches")
            } else {
                home.join(".cache")
            })
        })?;
    Some(base.join("creso-github-stars").join("counts.json"))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Loads the saved counts into `tracker`. A missing or unreadable file is ignored.
pub(crate) fn load(path: &Path, tracker: &mut StarTracker, now: Instant) {
    let fits = std::fs::metadata(path).is_ok_and(|meta| meta.len() <= MAX_FILE);
    let Some(entries) = fits
        .then(|| std::fs::read(path).ok())
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<BTreeMap<String, Entry>>(&bytes).ok())
    else {
        return;
    };
    let today = unix_now();
    for (slug, entry) in entries {
        let Some((owner, name)) = slug.split_once('/') else {
            continue;
        };
        // A count from the future (clock changed) counts as old.
        let age = Duration::from_secs(today.saturating_sub(entry.fetched));
        let Some(fetched_at) = now.checked_sub(age) else {
            continue;
        };
        let repo = GithubRepo {
            owner: owner.to_owned(),
            name: name.to_owned(),
        };
        tracker.remember(repo, entry.stars, fetched_at);
    }
}

/// Writes the tracker's counts. Failures are ignored: the cache only saves requests.
pub(crate) fn save(path: &Path, tracker: &StarTracker, now: Instant) {
    let today = unix_now();
    let entries: BTreeMap<String, Entry> = tracker
        .counts()
        .map(|(repo, stars, fetched_at)| {
            let age = now.saturating_duration_since(fetched_at).as_secs();
            let entry = Entry {
                stars,
                fetched: today.saturating_sub(age),
            };
            (repo.to_string(), entry)
        })
        .collect();
    let Ok(bytes) = serde_json::to_vec(&entries) else {
        return;
    };
    let Some(folder) = path.parent() else {
        return;
    };
    let temporary = path.with_extension("tmp");
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&temporary, bytes))
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{load, save};
    use crate::remote::GithubRepo;
    use crate::tracker::StarTracker;

    #[test]
    fn counts_survive_a_restart_with_their_age() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stars").join("counts.json");
        let now = Instant::now();
        let repo = GithubRepo {
            owner: "o".into(),
            name: "r".into(),
        };
        let mut tracker = StarTracker::default();
        let read_at = now.checked_sub(Duration::from_secs(120)).ok_or("clock")?;
        tracker.remember(repo.clone(), 42, read_at);
        save(&path, &tracker, now);

        let mut restored = StarTracker::default();
        load(&path, &mut restored, now);
        let [(found, stars, fetched_at)] = restored.counts().collect::<Vec<_>>()[..] else {
            return Err("expected one count".into());
        };
        assert_eq!((found, stars), (&repo, 42));
        let age = now.duration_since(fetched_at).as_secs();
        assert!((119..=121).contains(&age), "{age}");

        std::fs::write(&path, b"not json")?;
        let mut empty = StarTracker::default();
        load(&path, &mut empty, now);
        assert_eq!(empty.counts().count(), 0);
        Ok(())
    }
}
