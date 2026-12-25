//! The thread that holds the sleep block while there is a reason to stay awake.

use std::fmt::Display;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use super::{PowerSource, system};

/// How often a computer with a battery looks whether it is still plugged in.
const POWER_CHECK_INTERVAL: Duration = Duration::from_secs(30);

/// How often taking the block is tried before giving up, [`POWER_CHECK_INTERVAL`] apart. Right
/// after login the service that offers it may not run yet.
const MAX_ATTEMPTS: u32 = 10;

/// Whether a failure was already logged as a warning in this process.
static WARNED: AtomicBool = AtomicBool::new(false);

/// Keeps the computer awake until it is dropped, as long as it runs on external power.
///
/// Everything happens on a thread of its own: reading the power source, and taking and releasing
/// the block (which Windows binds to the thread). The block belongs to this process, so the
/// system removes it however the process ends.
#[derive(Debug)]
pub struct SleepBlocker {
    /// Never sent on: dropping it ends the thread, which releases the block.
    _stop: Sender<()>,
}

impl SleepBlocker {
    /// Starts to keep the computer awake. Failures are logged once; CresoEdit then works as
    /// before.
    ///
    /// # Errors
    ///
    /// Returns an error when the thread cannot be started.
    pub fn start() -> io::Result<Self> {
        let (stop, stopped) = mpsc::channel();
        thread::Builder::new()
            .name(String::from("keep-awake"))
            .spawn(move || {
                hold_until_stopped(
                    &stopped,
                    POWER_CHECK_INTERVAL,
                    system::power_source,
                    system::block_sleep,
                );
            })?;
        Ok(Self { _stop: stop })
    }
}

/// Holds a block from `block` while `power` reports external power, until `stopped` closes.
fn hold_until_stopped<B, P: Display, E: Display>(
    stopped: &Receiver<()>,
    interval: Duration,
    mut power: impl FnMut() -> Result<PowerSource, P>,
    mut block: impl FnMut() -> Result<B, E>,
) {
    let mut held = None;
    let mut failed_attempts = 0;
    loop {
        let source = power()
            .inspect_err(|err| warn_once("Could not read the power source", err))
            .ok();
        if !matches!(source, Some(PowerSource::NoBattery | PowerSource::External)) {
            if held.take().is_some() {
                tracing::info!("On battery: the computer may sleep");
            }
        } else if held.is_none() {
            match block() {
                Ok(taken) => {
                    tracing::info!("Keeping the computer awake");
                    held = Some(taken);
                    failed_attempts = 0;
                }
                Err(err) => {
                    warn_once("Could not keep the computer awake", &err);
                    failed_attempts += 1;
                    if failed_attempts == MAX_ATTEMPTS {
                        return;
                    }
                }
            }
        }
        // Without a battery the power source cannot change.
        if source == Some(PowerSource::NoBattery) && held.is_some() {
            let _ = stopped.recv();
            break;
        }
        if stopped.recv_timeout(interval) != Err(RecvTimeoutError::Timeout) {
            break;
        }
    }
    if held.is_some() {
        tracing::info!("No reason to stay awake: the computer may sleep");
    }
}

fn warn_once(message: &str, err: &impl Display) {
    if WARNED.swap(true, Ordering::Relaxed) {
        tracing::debug!(%err, "{message}");
    } else {
        tracing::warn!(%err, "{message}");
    }
}

#[cfg(test)]
mod tests;
