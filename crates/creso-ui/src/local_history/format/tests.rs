use std::path::PathBuf;
use std::time::SystemTime;

use creso_history::{Owner, RevertConflict, RevertOutcome, TimelineEntry, VersionSource};

use super::{entry_stats, entry_time, entry_title, undo_summary};

#[test]
fn summarizes_undo_results() {
    let mut outcome = RevertOutcome {
        restored: vec![PathBuf::from("/p/a.rs")],
        late_conflicts: Vec::new(),
    };
    assert_eq!(
        undo_summary(&outcome),
        "Undid this message's changes in 1 file."
    );
    outcome.restored.push(PathBuf::from("/p/b.rs"));
    outcome.late_conflicts.push(RevertConflict {
        path: PathBuf::from("c.rs"),
        reason: String::from("changed"),
    });
    assert_eq!(
        undo_summary(&outcome),
        "Undid this message's changes in 2 files. 1 file(s) changed in the meantime and were left as they are."
    );
}

#[test]
fn labels_timeline_entries() {
    let mut entry = TimelineEntry {
        version_id: 1,
        at: SystemTime::UNIX_EPOCH,
        source: VersionSource::Disk,
        owner: Owner::Unknown,
        owner_label: None,
        exists: true,
        lines_added: 2,
        lines_removed: 1,
        unreadable: false,
    };
    assert_eq!(entry_title(&entry), "Saved or changed on disk");
    assert_eq!(entry_stats(&entry), "+2 −1");
    entry.owner_label = Some(String::from("Claude Code · Fix login"));
    assert_eq!(entry_title(&entry), "Claude Code · Fix login");
    entry.source = VersionSource::Revert;
    assert_eq!(entry_title(&entry), "Agent changes undone");
    entry.unreadable = true;
    assert_eq!(entry_stats(&entry), "changes unknown");
    entry.exists = false;
    assert_eq!(entry_stats(&entry), "deleted");
}

#[test]
fn formats_times_relative_to_today() {
    use std::time::Duration;
    let tz = jiff::tz::TimeZone::UTC;
    // 2026-12-04 10:20:30 UTC
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_796_379_630);
    assert_eq!(entry_time(now, now, &tz), "10:20:30");
    let earlier = now - Duration::from_hours(48);
    assert_eq!(entry_time(earlier, now, &tz), "Wed 02 Dec 10:20");
}
