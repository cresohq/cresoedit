use std::error::Error;
use std::time::Duration;

use tokio::time::{Instant, timeout};

use super::{Change, FileId, Found, GONE_LIMIT};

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
