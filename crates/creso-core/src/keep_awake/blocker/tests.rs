use std::cell::{Cell, RefCell};
use std::sync::mpsc;
use std::time::Duration;

use super::{MAX_ATTEMPTS, PowerSource, hold_until_stopped};

/// Counts how many blocks are held.
struct Held<'a>(&'a Cell<usize>);

impl<'a> Held<'a> {
    fn take(count: &'a Cell<usize>) -> Self {
        count.set(count.get() + 1);
        Self(count)
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

/// Runs the loop over `sources` (it stops after the last one); returns how many blocks were held
/// when each source was read, and how many are left in the end.
fn run(sources: &[Result<PowerSource, &'static str>]) -> (Vec<usize>, usize) {
    let (stop, stopped) = mpsc::channel();
    let stop = RefCell::new(Some(stop));
    let held = Cell::new(0);
    let mut seen = Vec::new();
    let mut remaining = sources.iter();
    hold_until_stopped(
        &stopped,
        Duration::from_millis(1),
        || {
            seen.push(held.get());
            let source = remaining.next().copied().unwrap_or(Err("read too often"));
            if remaining.len() == 0 {
                stop.take();
            }
            source
        },
        || Ok::<_, &str>(Held::take(&held)),
    );
    (seen, held.get())
}

#[test]
fn unplugging_releases_the_block_and_plugging_in_takes_it_again() {
    use PowerSource::{Battery, External};
    let (seen, left) = run(&[
        Ok(Battery),
        Ok(External),
        Ok(External),
        Ok(Battery),
        Ok(External),
        Ok(External),
    ]);
    assert_eq!(seen, [0, 0, 1, 1, 0, 1]);
    assert_eq!(left, 0, "stopping releases the block");
}

#[test]
fn a_computer_without_a_battery_reads_the_power_source_once() {
    let (seen, left) = run(&[Ok(PowerSource::NoBattery)]);
    assert_eq!(seen, [0]);
    assert_eq!(left, 0);
}

#[test]
fn an_unknown_power_source_lets_the_computer_sleep() {
    let (seen, _) = run(&[
        Ok(PowerSource::External),
        Err("unreadable"),
        Err("unreadable"),
    ]);
    assert_eq!(seen, [0, 1, 0]);
}

#[test]
fn a_system_that_cannot_block_sleep_is_not_asked_forever() {
    // Kept open: the loop must end on its own.
    let (_stop, stopped) = mpsc::channel();
    let mut asked = 0;
    hold_until_stopped(
        &stopped,
        Duration::from_millis(1),
        || Ok::<_, &str>(PowerSource::NoBattery),
        || {
            asked += 1;
            Err::<(), _>("not supported")
        },
    );
    assert_eq!(asked, MAX_ATTEMPTS);
}

#[test]
fn a_service_that_starts_later_is_asked_again() {
    let (stop, stopped) = mpsc::channel::<()>();
    let mut stop = Some(stop);
    let mut asked = 0;
    let mut taken = false;
    hold_until_stopped(
        &stopped,
        Duration::from_millis(1),
        || Ok::<_, &str>(PowerSource::NoBattery),
        || {
            asked += 1;
            if asked < 3 {
                return Err("not running yet");
            }
            taken = true;
            drop(stop.take());
            Ok(())
        },
    );
    assert!(taken);
}
