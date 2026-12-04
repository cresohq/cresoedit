//! Retention: drops old versions and turns, caps the stored size, and deletes orphaned objects.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use tracing::{info, warn};

use crate::blobs::BlobStore;
use crate::log::Record;
use crate::model::to_ms;
use crate::store::HistoryLimits;

const MARKER: &str = "compacted";
const INTERVAL: Duration = Duration::from_hours(24);

/// Compacts at most once a day. Returns the records to keep when the log should be rewritten.
pub(crate) fn run_if_due(
    dir: &Path,
    blobs: &BlobStore,
    records: &[Record],
    limits: HistoryLimits,
) -> Option<Vec<Record>> {
    let marker = dir.join(MARKER);
    let due = fs::metadata(&marker)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_none_or(|elapsed| elapsed >= INTERVAL);
    if !due {
        return None;
    }
    let now = to_ms(SystemTime::now());
    let kept = select(records, now, limits, |blob| blobs.stored_size(blob));
    let referenced: HashSet<&str> = kept
        .iter()
        .filter_map(|record| match record {
            Record::Version { b: Some(blob), .. } => Some(blob.as_str()),
            _ => None,
        })
        .collect();
    match blobs.retain(&referenced) {
        Ok(removed) if removed > 0 => info!(removed, "Pruned local history objects"),
        Ok(_) => {}
        Err(err) => warn!(?err, "Could not prune local history objects"),
    }
    let _ = fs::write(&marker, b"");
    (kept.len() != records.len() || kept != records).then_some(kept)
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
    let mut kept: Vec<Record> = records
        .iter()
        .filter(|record| match record {
            Record::Version { t, .. } | Record::End { t, .. } => *t >= cutoff,
            Record::Claim { start, .. } => *start >= cutoff,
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
mod tests {
    use std::time::Duration;

    use super::select;
    use crate::log::Record;
    use crate::model::VersionSource;
    use crate::store::HistoryLimits;

    fn version(id: u64, t: u64, blob: &str) -> Record {
        Record::Version {
            id,
            p: "a.txt".into(),
            t,
            b: Some(blob.into()),
            s: VersionSource::Disk,
            c: true,
        }
    }

    #[test]
    fn drops_old_records_and_breaks_continuity_at_the_new_start() {
        let limits = HistoryLimits {
            max_age: Duration::from_millis(100),
            max_total_bytes: u64::MAX,
            max_file_bytes: 1,
        };
        let records = vec![
            version(1, 10, "a"),
            version(2, 950, "b"),
            Record::Claim {
                chat: "c".into(),
                prompt: 1,
                label: "Agent".into(),
                start: 10,
                t: 10,
                p: "a.txt".into(),
            },
            version(3, 990, "c"),
        ];
        let kept = select(&records, 1_000, limits, |_| 1);
        assert_eq!(kept.len(), 2);
        assert!(matches!(
            kept.first(),
            Some(Record::Version {
                id: 2,
                c: false,
                ..
            })
        ));
        assert!(matches!(
            kept.get(1),
            Some(Record::Version { id: 3, c: true, .. })
        ));
    }

    #[test]
    fn caps_total_size_by_dropping_oldest_versions() {
        let limits = HistoryLimits {
            max_age: Duration::from_secs(3600),
            max_total_bytes: 20,
            max_file_bytes: 1,
        };
        let records = vec![version(1, 1, "a"), version(2, 2, "a"), version(3, 3, "b")];
        let kept = select(&records, 10, limits, |_| 10);
        assert_eq!(kept.len(), 3);
        let limits = HistoryLimits {
            max_total_bytes: 10,
            ..limits
        };
        let kept = select(&records, 10, limits, |_| 10);
        assert_eq!(kept.len(), 1);
        assert!(matches!(kept.first(), Some(Record::Version { id: 3, .. })));
    }
}
