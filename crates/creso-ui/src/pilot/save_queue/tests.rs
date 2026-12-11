use std::error::Error;
use std::path::Path;

use creso_pilot::{PilotSettings, PilotStore};
use tempfile::tempdir;

use super::CoalescedSave;

fn settings_with_retry(retry_minutes: u32) -> PilotSettings {
    PilotSettings {
        retry_minutes,
        ..PilotSettings::default()
    }
}

#[test]
fn idle_enqueue_starts_immediately_and_finish_returns_to_idle() {
    let mut queue = CoalescedSave::new();
    assert_eq!(queue.enqueue(1_u32), Some(1));
    assert_eq!(queue.finish(), None);
    assert_eq!(queue.enqueue(2), Some(2));
    assert_eq!(queue.finish(), None);
}

#[test]
fn rapid_edits_coalesce_so_newest_always_lands_last() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store = PilotStore::in_base(temp.path(), Path::new("/project"));
    let mut queue = CoalescedSave::default();
    let mut written = Vec::new();

    // First edit starts immediately; rapid edits while it is in flight coalesce to the newest.
    let first = queue.enqueue(settings_with_retry(1));
    assert_eq!(first.as_ref().map(|s| s.retry_minutes), Some(1));
    assert_eq!(queue.enqueue(settings_with_retry(2)), None);
    assert_eq!(queue.enqueue(settings_with_retry(3)), None);
    assert_eq!(queue.enqueue(settings_with_retry(4)), None);

    // Save 1 finishes on disk, triggering the coalesced follow-up (4).
    if let Some(settings) = first {
        store.save_settings(&settings)?;
        written.push(settings.retry_minutes);
    }
    let second = queue.finish();
    assert_eq!(second.as_ref().map(|s| s.retry_minutes), Some(4));

    // More edits arrive while save 4 is running; they coalesce to 6.
    assert_eq!(queue.enqueue(settings_with_retry(5)), None);
    assert_eq!(queue.enqueue(settings_with_retry(6)), None);

    if let Some(settings) = second {
        store.save_settings(&settings)?;
        written.push(settings.retry_minutes);
    }
    let third = queue.finish();
    assert_eq!(third.as_ref().map(|s| s.retry_minutes), Some(6));

    if let Some(settings) = third {
        store.save_settings(&settings)?;
        written.push(settings.retry_minutes);
    }
    assert_eq!(queue.finish(), None);
    assert_eq!(written, vec![1, 4, 6]);
    assert_eq!(store.load_settings()?, Some(settings_with_retry(6)));
    Ok(())
}

#[test]
fn reverting_to_earlier_value_while_saving_still_writes_final_value() {
    let mut queue = CoalescedSave::new();
    assert_eq!(queue.enqueue(false), Some(false));
    // Toggled back while `false` is still being written to disk.
    assert_eq!(queue.enqueue(true), None);
    assert_eq!(queue.finish(), Some(true));
    assert_eq!(queue.finish(), None);
}
