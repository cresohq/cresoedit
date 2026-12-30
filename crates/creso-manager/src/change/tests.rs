use std::error::Error;
use std::time::Duration;

use notify::event::{CreateKind, Flag};
use notify::{Event, EventKind};
use tokio::time::{Instant, timeout};

use super::{Change, FileId, Found, GONE_LIMIT, concerns, reported_names};

/// An editor may stay open for days after its program was removed.
#[tokio::test]
async fn a_program_that_is_gone_for_long_wakes_nobody_up() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("program");
    std::fs::write(&path, "")?;
    let mut change = Change::new(false);
    let file = FileId::of(&path).ok_or("no file")?;
    std::fs::remove_file(&path)?;
    change.own = Some(Found { path, file });

    assert!(!change.look(false));
    assert!(change.wake_at.is_some_and(|at| at > Instant::now()));
    assert!(!change.is_over());
    change.gone_since = Instant::now().checked_sub(GONE_LIMIT + Duration::from_secs(1));
    assert!(change.gone_since.is_some(), "the computer just started");
    assert!(!change.look(false));
    assert!(change.is_over());
    let woken = timeout(Duration::from_millis(50), change.next()).await;
    assert!(woken.is_err(), "it spins");
    Ok(())
}

/// On macOS an update of a program below `/var` or another link was missed.
#[test]
fn an_update_counts_under_the_real_path_too() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let real = folder.path().canonicalize()?.join("real");
    let link = folder.path().join("link");
    std::fs::create_dir(&real)?;
    std::os::unix::fs::symlink(&real, &link)?;
    let names = reported_names(&[link.join("program")]);
    // The program itself need not be there: an update may remove it first.
    for path in [link.join("program"), real.join("program")] {
        assert!(names.contains(&path), "{names:?}");
    }
    Ok(())
}

/// On macOS an update was missed while many other files changed.
#[test]
fn an_event_that_says_something_was_missed_counts() {
    let names = ["/apps/program".into()];
    let created = || Event::new(EventKind::Create(CreateKind::File));
    let missed = || Event::new(EventKind::Other).set_flag(Flag::Rescan);
    for (name, event, expected) in [
        (
            "the program",
            created().add_path("/apps/program".into()),
            true,
        ),
        (
            "another file",
            created().add_path("/apps/other".into()),
            false,
        ),
        (
            "missed below a folder above",
            missed().add_path("/".into()),
            true,
        ),
        ("missed without a path", missed(), true),
    ] {
        assert_eq!(concerns(&event, &names), expected, "{name}");
    }
}
