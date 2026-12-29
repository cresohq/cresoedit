//! Retention: drops old versions and turns, caps the stored size, and deletes orphaned objects.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use tracing::{info, warn};

use crate::blobs::BlobStore;
use crate::log::Record;
use crate::model::to_ms;
use crate::store::HistoryLimits;

const MARKER: &str = "compacted";
const INTERVAL: Duration = Duration::from_hours(24);

/// Objects a compaction must not delete besides the ones kept records reference.
#[derive(Debug, Default)]
pub(crate) struct Keep<'a> {
    /// Objects still in use elsewhere.
    pub(crate) objects: HashSet<&'a str>,
    /// Objects written more recently than this may belong to a version being recorded.
    pub(crate) younger_than: Duration,
}

/// Compacts at most once a day, and whenever the limits changed since the last run. When records
/// were dropped, `rewrite` replaces the log with the kept ones first; objects are pruned only
/// after that succeeded, so the log on disk never references a deleted object. Returns the kept
/// records when the log was rewritten.
///
/// # Errors
///
/// Returns the error of `rewrite`, leaving every object and the compaction marker untouched.
pub(crate) fn run_if_due(
    dir: &Path,
    blobs: &BlobStore,
    records: &[Record],
    limits: HistoryLimits,
    keep: &Keep<'_>,
    rewrite: impl FnOnce(&[Record]) -> io::Result<()>,
) -> io::Result<Option<Vec<Record>>> {
    let marker = dir.join(MARKER);
    let fingerprint = limits_fingerprint(limits);
    if !is_due(&marker, &fingerprint) {
        return Ok(None);
    }
    let now = to_ms(SystemTime::now());
    let kept = select(records, now, limits, |blob| blobs.stored_size(blob));
    let changed = kept.len() != records.len() || kept != records;
    if changed {
        rewrite(&kept)?;
    }
    let mut referenced: HashSet<&str> = kept
        .iter()
        .filter_map(|record| match record {
            Record::Version { b: Some(blob), .. } => Some(blob.as_str()),
            _ => None,
        })
        .collect();
    referenced.extend(keep.objects.iter().copied());
    match blobs.retain(&referenced, keep.younger_than) {
        Ok(removed) if removed > 0 => info!(removed, "Pruned local history objects"),
        Ok(_) => {}
        Err(err) => warn!(?err, "Could not prune local history objects"),
    }
    if let Err(err) = fs::write(&marker, fingerprint.as_bytes()) {
        warn!(
            ?err,
            "Could not note that local history was pruned; it is pruned again next time"
        );
    }
    Ok(changed.then_some(kept))
}

/// Due when the marker is missing, older than a day, or written for other limits.
fn is_due(marker: &Path, fingerprint: &str) -> bool {
    let Ok(meta) = fs::metadata(marker) else {
        return true;
    };
    let stale = meta
        .modified()
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_none_or(|elapsed| elapsed >= INTERVAL);
    stale || fs::read_to_string(marker).ok().as_deref() != Some(fingerprint)
}

/// The retention limits a compaction ran with, as stored in the marker file.
fn limits_fingerprint(limits: HistoryLimits) -> String {
    format!("{} {}", limits.max_age.as_millis(), limits.max_total_bytes)
}

/// Keeps records newer than `max_age`, then drops the oldest versions until the referenced
/// objects fit `max_total_bytes`. The first remaining version of each file loses continuity.
pub(crate) fn select(
    records: &[Record],
    now_ms: u64,
    limits: HistoryLimits,
    stored_size: impl Fn(&str) -> u64,
) -> Vec<Record> {
    let max_age = u64::try_from(limits.max_age.as_millis()).unwrap_or(u64::MAX);
    let cutoff = now_ms.saturating_sub(max_age);
    let claimed: HashSet<(&String, u64)> = records
        .iter()
        .filter_map(|record| match record {
            Record::Claim {
                chat,
                prompt,
                start,
                ..
            } if *start >= cutoff => Some((chat, *prompt)),
            _ => None,
        })
        .collect();
    let mut kept: Vec<Record> = records
        .iter()
        .filter(|record| match record {
            Record::Version { t, .. } | Record::End { t, .. } => *t >= cutoff,
            Record::Claim { start, .. } => *start >= cutoff,
            Record::Missed { chat, prompt, .. } => claimed.contains(&(chat, *prompt)),
        })
        .cloned()
        .collect();

    // Size cap: count each object once, then drop the oldest versions first.
    let mut sizes: HashMap<String, (u64, usize)> = HashMap::new();
    for record in &kept {
        if let Record::Version { b: Some(blob), .. } = record {
            sizes
                .entry(blob.clone())
                .or_insert_with(|| (stored_size(blob), 0))
                .1 += 1;
        }
    }
    let mut total: u64 = sizes.values().map(|(size, _)| size).sum();
    let mut drop_ids = HashSet::new();
    let mut versions: Vec<(u64, u64, Option<&String>)> = kept
        .iter()
        .filter_map(|record| match record {
            Record::Version { id, t, b, .. } => Some((*t, *id, b.as_ref())),
            _ => None,
        })
        .collect();
    versions.sort_unstable();
    for (_, id, blob) in versions {
        if total <= limits.max_total_bytes {
            break;
        }
        drop_ids.insert(id);
        if let Some((size, uses)) = blob.and_then(|blob| sizes.get_mut(blob)) {
            *uses -= 1;
            if *uses == 0 {
                total = total.saturating_sub(*size);
            }
        }
    }
    kept.retain(|record| !matches!(record, Record::Version { id, .. } if drop_ids.contains(id)));

    let mut seen = HashSet::new();
    for record in &mut kept {
        if let Record::Version { p, c, .. } = record
            && seen.insert(p.clone())
        {
            *c = false;
        }
    }
    kept
}

#[cfg(test)]
mod tests;
