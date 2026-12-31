use std::error::Error;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{
    Claim, FOREIGN_PORT_RETRY_DELAY, HandoverPaths, MAX_UNWATCHED_RETRIES, QUICK_BIND_RETRY_DELAY,
    Standby, UNWATCHED_RETRY_DELAY, bind_retry_delay, claim, standby_retry_delay,
};

type TestResult = Result<(), Box<dyn Error>>;

const WAKE_TIMEOUT: Duration = Duration::from_secs(60);

/// Environment variable that turns [`child_process_holds_the_port`] into a lock holder.
const CHILD_DIR_ENV: &str = "CRESO_REMOTE_HANDOVER_TEST_DIR";

fn paths(dir: &tempfile::TempDir) -> HandoverPaths {
    HandoverPaths::in_dir(&dir.path().join("remote"), 4789)
}

fn is_acquired(claim: &Claim) -> bool {
    matches!(claim, Claim::Acquired(_))
}

fn standby_on(claim: Claim) -> Result<(Standby, mpsc::Receiver<()>), Box<dyn Error>> {
    let Claim::HeldByOther(Some(waiter)) = claim else {
        return Err("expected a connectable holder".into());
    };
    let (tx, rx) = mpsc::channel();
    let standby = Standby::spawn(waiter, move || {
        let _ = tx.send(());
    })?;
    Ok((standby, rx))
}

/// Claims the port right after a release. On Windows a standby that notices the release holds the
/// lock for an instant, so the claim may need another try, as in the app.
fn claim_released(paths: &HandoverPaths) -> Result<Claim, Box<dyn Error>> {
    let deadline = Instant::now() + WAKE_TIMEOUT;
    loop {
        let claim = claim(paths)?;
        if is_acquired(&claim) || Instant::now() > deadline {
            return Ok(claim);
        }
        std::thread::yield_now();
    }
}

#[test]
fn only_one_claim_wins_while_the_lease_is_held() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let first = claim(&paths)?;
    assert!(is_acquired(&first));
    let second = claim(&paths)?;
    assert!(matches!(second, Claim::HeldByOther(Some(_))));
    let third = claim(&paths)?;
    assert!(matches!(third, Claim::HeldByOther(Some(_))));
    Ok(())
}

#[test]
#[cfg(windows)]
fn released_lock_can_be_reclaimed_without_a_socket() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let lease = claim(&paths)?;
    assert!(is_acquired(&lease));
    drop(lease);
    assert!(is_acquired(&claim(&paths)?));
    Ok(())
}

#[test]
fn ports_are_independent() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("remote");
    let first = claim(&HandoverPaths::in_dir(&root, 4789))?;
    let other_port = claim(&HandoverPaths::in_dir(&root, 4790))?;
    assert!(is_acquired(&first));
    assert!(is_acquired(&other_port));
    Ok(())
}

#[test]
fn standby_takes_over_after_release() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let lease = claim(&paths)?;
    let (standby, woke) = standby_on(claim(&paths)?)?;
    assert!(woke.try_recv().is_err());

    let released = Instant::now();
    drop(lease);
    woke.recv_timeout(WAKE_TIMEOUT)?;
    assert!(released.elapsed() < Duration::from_secs(1));
    drop(standby);
    assert!(is_acquired(&claim(&paths)?));
    Ok(())
}

#[test]
fn only_one_of_several_standbys_wins_the_takeover() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let lease = claim(&paths)?;
    let (first, first_woke) = standby_on(claim(&paths)?)?;
    let (second, second_woke) = standby_on(claim(&paths)?)?;

    drop(lease);
    first_woke.recv_timeout(WAKE_TIMEOUT)?;
    second_woke.recv_timeout(WAKE_TIMEOUT)?;
    drop((first, second));

    let winner = claim(&paths)?;
    let loser = claim(&paths)?;
    assert!(is_acquired(&winner));
    // The loser waits on the new winner and wakes once that one releases too.
    let (_standby, loser_woke) = standby_on(loser)?;
    drop(winner);
    loser_woke.recv_timeout(WAKE_TIMEOUT)?;
    assert!(is_acquired(&claim(&paths)?));
    Ok(())
}

#[test]
#[cfg(unix)]
fn a_holder_going_away_is_claimed_again_once_its_lock_is_released() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let Claim::Acquired(mut lease) = claim(&paths)? else {
        return Err("expected to win the port".into());
    };
    let (_standby, woke) = standby_on(claim(&paths)?)?;

    // A process that exits closes its socket a moment before its lock.
    drop(lease.listener.take());
    woke.recv_timeout(WAKE_TIMEOUT)?;
    assert!(matches!(claim(&paths)?, Claim::HeldByOther(None)));
    drop(lease);
    assert!(is_acquired(&claim(&paths)?));
    Ok(())
}

#[test]
fn a_standby_that_lost_the_takeover_can_still_be_cancelled() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let lease = claim(&paths)?;
    let (first, first_woke) = standby_on(claim(&paths)?)?;
    let (second, second_woke) = standby_on(claim(&paths)?)?;
    drop(lease);
    first_woke.recv_timeout(WAKE_TIMEOUT)?;
    // The first standby wins before the second one acts on its wake-up.
    let winner = claim_released(&paths)?;
    assert!(is_acquired(&winner));
    // Wait for the second wake-up before cancelling: a drop that comes first suppresses the
    // callback, which is correct but would make this check racy. On Windows a standby looks at
    // the lock now and then, so it may miss the release and go on waiting for the winner.
    if cfg!(unix) {
        second_woke.recv_timeout(WAKE_TIMEOUT)?;
    }
    let started = Instant::now();
    drop((first, second));
    assert!(started.elapsed() < Duration::from_secs(1));
    Ok(())
}

/// Whether or not the standby notices the moment between two holders, it wakes at the latest when
/// the new one releases the port.
#[test]
fn a_standby_that_missed_a_takeover_wakes_for_the_new_holder() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let lease = claim(&paths)?;
    let (_standby, woke) = standby_on(claim(&paths)?)?;
    drop(lease);
    let winner = claim_released(&paths)?;
    assert!(is_acquired(&winner));
    drop(winner);
    woke.recv_timeout(WAKE_TIMEOUT)?;
    Ok(())
}

#[test]
fn dropping_a_standby_ends_the_wait_without_the_callback() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let lease = claim(&paths)?;
    let (standby, woke) = standby_on(claim(&paths)?)?;

    let started = Instant::now();
    drop(standby);
    assert!(started.elapsed() < Duration::from_secs(1));
    // The thread is joined and dropped its sender without calling back.
    assert!(matches!(
        woke.recv_timeout(Duration::from_millis(50)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    drop(lease);
    Ok(())
}

#[test]
#[cfg(unix)]
fn a_holder_without_socket_cannot_be_waited_on() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    let lease = claim(&paths)?;
    std::fs::remove_file(&paths.socket)?;
    assert!(matches!(claim(&paths)?, Claim::HeldByOther(None)));
    drop(lease);
    assert!(is_acquired(&claim(&paths)?));
    Ok(())
}

#[test]
#[cfg(unix)]
fn a_stale_socket_from_a_crash_does_not_block_a_new_claim() -> TestResult {
    let dir = tempfile::tempdir()?;
    let paths = paths(&dir);
    drop(claim(&paths)?);
    std::fs::write(&paths.socket, b"stale")?;
    let lease = claim(&paths)?;
    assert!(is_acquired(&lease));
    assert!(matches!(claim(&paths)?, Claim::HeldByOther(Some(_))));
    Ok(())
}

/// Holds the port in a child process when [`CHILD_DIR_ENV`] is set; a no-op otherwise.
#[test]
fn child_process_holds_the_port() -> TestResult {
    let Some(dir) = std::env::var_os(CHILD_DIR_ENV) else {
        return Ok(());
    };
    let dir = std::path::PathBuf::from(dir);
    let lease = claim(&HandoverPaths::in_dir(&dir.join("remote"), 4789))?;
    if !is_acquired(&lease) {
        return Err("child expected to win the port".into());
    }
    std::fs::write(dir.join("ready"), b"")?;
    // Hold the lease until the parent kills this process.
    std::thread::sleep(Duration::from_secs(60));
    drop(lease);
    Ok(())
}

/// Kills the child process when a test ends early.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn takeover_after_the_serving_process_is_killed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut child = KillOnDrop(
        Command::new(std::env::current_exe()?)
            .args(["--exact", "handover::tests::child_process_holds_the_port"])
            .env(CHILD_DIR_ENV, dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let ready = dir.path().join("ready");
    let deadline = Instant::now() + WAKE_TIMEOUT;
    while !ready.exists() {
        if Instant::now() > deadline {
            return Err("child process never claimed the port".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let paths = paths(&dir);
    let (_standby, woke) = standby_on(claim(&paths)?)?;
    child.0.kill()?;
    child.0.wait()?;
    woke.recv_timeout(WAKE_TIMEOUT)?;
    assert!(is_acquired(&claim(&paths)?));
    Ok(())
}

#[test]
fn retry_delay_is_quick_first_then_slow_and_only_for_a_port_in_use() {
    assert_eq!(bind_retry_delay(0, true), Some(QUICK_BIND_RETRY_DELAY));
    assert_eq!(bind_retry_delay(2, true), Some(QUICK_BIND_RETRY_DELAY));
    assert_eq!(bind_retry_delay(3, true), Some(FOREIGN_PORT_RETRY_DELAY));
    assert_eq!(bind_retry_delay(50, true), Some(FOREIGN_PORT_RETRY_DELAY));
    assert_eq!(bind_retry_delay(0, false), None);
    assert_eq!(bind_retry_delay(9, false), None);
}

#[test]
fn standby_retry_is_quick_while_the_holder_goes_away_then_slow() {
    assert_eq!(standby_retry_delay(0), UNWATCHED_RETRY_DELAY);
    assert_eq!(
        standby_retry_delay(MAX_UNWATCHED_RETRIES - 1),
        UNWATCHED_RETRY_DELAY
    );
    assert_eq!(
        standby_retry_delay(MAX_UNWATCHED_RETRIES),
        FOREIGN_PORT_RETRY_DELAY
    );
}
