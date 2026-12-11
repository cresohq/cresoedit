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

#[test]
fn runs_again_only_when_the_limits_change() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let blobs = crate::blobs::BlobStore::new(dir.path());
    let kept = blobs.put("kept")?;
    let orphan = blobs.put("orphan")?;
    let limits = HistoryLimits::default();
    let keep = super::Keep {
        objects: std::collections::HashSet::from([kept.as_str()]),
        younger_than: Duration::ZERO,
    };
    assert_eq!(
        super::run_if_due(dir.path(), &blobs, &[], limits, &keep, |_| Ok(()))?,
        None
    );
    assert!(blobs.get(&kept).is_ok());
    assert!(blobs.get(&orphan).is_err());

    let orphan = blobs.put("orphan")?;
    assert_eq!(
        super::run_if_due(dir.path(), &blobs, &[], limits, &keep, |_| Ok(()))?,
        None
    );
    assert!(
        blobs.get(&orphan).is_ok(),
        "not due again with the same limits"
    );

    let smaller = HistoryLimits {
        max_total_bytes: 1,
        ..limits
    };
    assert_eq!(
        super::run_if_due(dir.path(), &blobs, &[], smaller, &keep, |_| Ok(()))?,
        None
    );
    assert!(blobs.get(&orphan).is_err(), "changed limits compact again");
    Ok(())
}

#[test]
fn a_failed_log_rewrite_prunes_nothing_and_stays_due() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let blobs = crate::blobs::BlobStore::new(dir.path());
    let old = blobs.put("old")?;
    let orphan = blobs.put("orphan")?;
    let records = vec![version(1, 1, &old)];
    let tiny = HistoryLimits {
        max_total_bytes: 0,
        ..HistoryLimits::default()
    };
    let keep = super::Keep::default();
    let failed = super::run_if_due(dir.path(), &blobs, &records, tiny, &keep, |_| {
        Err(std::io::Error::other("disk full"))
    });
    assert!(failed.is_err());
    assert!(
        blobs.get(&old).is_ok(),
        "the unchanged log still references it"
    );
    assert!(blobs.get(&orphan).is_ok());

    let mut written = None;
    let kept = super::run_if_due(dir.path(), &blobs, &records, tiny, &keep, |kept| {
        written = Some(kept.to_vec());
        Ok(())
    })?;
    assert_eq!(kept, Some(Vec::new()), "still due after the failure");
    assert_eq!(written, Some(Vec::new()));
    assert!(blobs.get(&old).is_err());
    assert!(blobs.get(&orphan).is_err());
    Ok(())
}
