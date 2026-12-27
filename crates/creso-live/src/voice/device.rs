//! Which part of the computer the voice runs on.
//!
//! A graphics card is many times faster than needed. Integrated graphics are not: they can be
//! slower than the processor next to them, and slower than speech. Nobody can tell from their
//! names, so the voice says something to itself first.

use std::time::{Duration, Instant};

use tracing::{debug, info};

use super::VoiceError;
use super::client::{Generated, VoiceClient};

/// What `--device` can name, the one to try first in front. `None` leaves it to the program: a
/// graphics card, integrated graphics, or the processor, whatever it finds first.
pub(super) const DEVICES: &[Option<&str>] = if cfg!(target_os = "macos") {
    &[Some("MTL0")]
} else {
    &[None, Some("CPU")]
};

/// How long a choice stands. A device it skipped may only have been busy or failed once.
const REMEMBERED_FOR: Duration = Duration::from_hours(1);

/// The device chosen last, so that a slow one is not measured before every call.
#[derive(Debug, Default)]
pub(super) struct Remembered(Option<(usize, Instant)>);

impl Remembered {
    /// Using a device again does not make its choice younger: skipped ones get another chance.
    pub(super) fn set(&mut self, device: usize, now: Instant) {
        if self.current(now) != Some(device) {
            self.0 = Some((device, now));
        }
    }

    fn current(&self, now: Instant) -> Option<usize> {
        self.0
            .filter(|(_, at)| now.saturating_duration_since(*at) < REMEMBERED_FOR)
            .map(|(device, _)| device)
    }

    pub(super) const fn forget(&mut self) {
        self.0 = None;
    }

    /// Places in [`DEVICES`] in the order to try them.
    pub(super) fn order(&self, now: Instant) -> impl Iterator<Item = usize> + use<> {
        let last = self.current(now);
        let others = (0..DEVICES.len()).filter(move |device| Some(*device) != last);
        last.into_iter().chain(others)
    }
}

/// Whether to try this place in [`DEVICES`] after another one was not good.
///
/// `list` asks the program for its devices and gives nothing when that hangs, as it does with a
/// broken graphics driver. Then only the processor is left.
pub(super) fn worth_trying(device: usize, list: impl FnOnce() -> Option<String>) -> bool {
    let Some(output) = list() else {
        return DEVICES.get(device) == Some(&Some("CPU"));
    };
    listed_devices(&output).is_none_or(|devices| devices.iter().any(|name| *name != "CPU"))
}

/// The devices the program lists when it is asked for one it does not know.
pub(super) fn listed_devices(output: &str) -> Option<Vec<&str>> {
    let (_, names) = output.split_once("not found. Available:")?;
    Some(names.lines().next()?.split_whitespace().collect())
}

/// Seconds of sound per second of work. Slower than this, the voice stutters.
pub(super) const SLOWEST_SPEED: f64 = 1.05;
/// From here on, sound can be played while the rest of the sentence is still being made.
pub(super) const GOOD_SPEED: f64 = 1.5;

/// Also loads the rest of the model and prepares the graphics card, which takes seconds the first
/// time.
const FIRST_WORDS: &str = "Hello, this is me.";
const FIRST_LIMIT: Duration = Duration::from_secs(10);
const TEST_WORDS: &str = "This is a sentence to find out how fast I can speak on this computer.";
const TEST_LIMIT: Duration = Duration::from_secs(3);

/// How fast the voice is, measured with a few words nobody hears.
pub(super) fn measure(client: &VoiceClient) -> Result<f64, VoiceError> {
    let first = client.measure(FIRST_WORDS, FIRST_LIMIT)?.speed();
    if first >= GOOD_SPEED {
        return Ok(first);
    }
    let then = client
        .measure(TEST_WORDS, TEST_LIMIT)
        .map(Generated::speed)?;
    Ok(first.max(then))
}

/// Takes the first of `devices` with a good speed, else the fastest that does not stutter.
///
/// `start` starts the voice on a device and measures it. `again` measures the fastest once more
/// before giving up, because the computer may only have been busy for a moment. Returns the place
/// of the device in `devices`, too.
pub(super) fn choose<Voice>(
    devices: impl Iterator<Item = usize>,
    mut start: impl FnMut(usize) -> Result<(Voice, f64), VoiceError>,
    again: impl FnOnce(&mut Voice) -> Result<f64, VoiceError>,
) -> Result<(usize, Voice), VoiceError> {
    let mut best: Option<(usize, Voice, f64)> = None;
    let mut failed = None;
    for device in devices {
        match start(device) {
            Ok((voice, speed)) => {
                info!(device, speed, "Measured the voice");
                if speed >= GOOD_SPEED {
                    return Ok((device, voice));
                }
                if best.as_ref().is_none_or(|(_, _, other)| speed > *other) {
                    best = Some((device, voice, speed));
                }
            }
            Err(err) => {
                debug!(device, %err, "The voice does not work on this device");
                if failed.is_none() || matches!(err, VoiceError::TooSlow) {
                    failed = Some(err);
                }
            }
        }
    }
    match best {
        Some((device, voice, speed)) if speed >= SLOWEST_SPEED => Ok((device, voice)),
        Some((device, mut voice, _)) => {
            let speed = again(&mut voice)?;
            info!(device, speed, "Measured the voice again");
            if speed < SLOWEST_SPEED {
                return Err(VoiceError::TooSlow);
            }
            Ok((device, voice))
        }
        None => Err(failed.unwrap_or(VoiceError::NotReady)),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{DEVICES, REMEMBERED_FOR, Remembered, choose, listed_devices, worth_trying};
    use crate::voice::VoiceError;

    /// What is chosen between devices of these speeds (`None` does not start), and how many
    /// were started.
    fn chosen(speeds: &[Option<f64>]) -> (Result<usize, VoiceError>, usize) {
        chosen_with(speeds, 0.5)
    }

    /// The same, when the fastest device has the speed `again` the second time.
    fn chosen_with(speeds: &[Option<f64>], again: f64) -> (Result<usize, VoiceError>, usize) {
        let mut started = 0;
        let start = |device| {
            started += 1;
            let speed = speeds.get(device).copied().flatten();
            Ok(((), speed.ok_or(VoiceError::NotReady)?))
        };
        let choice = choose(0..speeds.len(), start, |()| Ok(again));
        (choice.map(|(device, ())| device), started)
    }

    #[test]
    fn a_choice_is_remembered_for_a_while() {
        let start = Instant::now();
        let last = DEVICES.len() - 1;
        let mut remembered = Remembered::default();
        assert_eq!(remembered.order(start).next(), Some(0));
        remembered.set(last, start);
        assert_eq!(remembered.order(start).next(), Some(last));
        assert_eq!(remembered.order(start).count(), DEVICES.len());
        remembered.set(last, start + REMEMBERED_FOR / 2);
        assert_eq!(remembered.order(start + REMEMBERED_FOR).next(), Some(0));
        remembered.forget();
        let soon = start + Duration::from_secs(1);
        assert_eq!(remembered.order(soon).next(), Some(0));
    }

    #[test]
    fn the_devices_of_the_computer_are_read() {
        let output = "[Load] x\n--device ? not found. Available: Vulkan0 Vulkan1 CPU\nUsage: y";
        let devices = ["Vulkan0", "Vulkan1", "CPU"];
        assert_eq!(listed_devices(output).as_deref(), Some(&devices[..]));
        assert_eq!(listed_devices("Usage: y"), None);
    }

    #[test]
    fn only_devices_that_can_help_are_tried_next() {
        if cfg!(target_os = "macos") {
            return; // There is only one device.
        }
        let list = |names: &str| Some(format!("--device ? not found. Available: {names}\n"));
        let (graphics, processor) = (0, 1);
        for device in [graphics, processor] {
            assert!(worth_trying(device, || list("Vulkan0 CPU")));
            assert!(!worth_trying(device, || list("CPU")));
            assert!(worth_trying(device, || Some(String::new())));
        }
        assert!(worth_trying(processor, || None));
        assert!(!worth_trying(graphics, || None));
    }

    #[test]
    fn a_fast_device_is_taken_without_trying_others() {
        assert!(matches!(chosen(&[Some(18.0), Some(2.7)]), (Ok(0), 1)));
    }

    #[test]
    fn a_slow_or_broken_device_gives_way_to_the_next() {
        assert!(matches!(chosen(&[Some(1.0), Some(2.7)]), (Ok(1), 2)));
        assert!(matches!(chosen(&[None, Some(2.7)]), (Ok(1), 2)));
        assert!(matches!(chosen(&[Some(1.3), Some(1.1)]), (Ok(0), 2)));
        assert!(matches!(chosen(&[Some(1.3), None]), (Ok(0), 2)));
    }

    #[test]
    fn the_fastest_device_gets_a_second_chance() {
        let busy = [Some(0.4), Some(0.7)];
        assert!(matches!(chosen_with(&busy, 1.8), (Ok(1), 2)));
        let slow = chosen_with(&busy, 0.7).0;
        assert!(matches!(slow, Err(VoiceError::TooSlow)));
    }

    #[test]
    fn a_computer_without_a_fast_enough_device_is_too_slow() {
        let slow = chosen(&[Some(0.4), Some(1.0)]).0;
        assert!(matches!(slow, Err(VoiceError::TooSlow)));
        assert!(matches!(chosen(&[None, None]).0, Err(VoiceError::NotReady)));
    }
}
