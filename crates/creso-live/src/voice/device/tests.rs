use std::time::{Duration, Instant};

use super::{
    AGAIN_FOR, DEVICES, REMEMBERED_FOR, Remembered, choose, listed_devices, measure, measure_again,
    until_fast_enough, worth_trying,
};
use crate::voice::test_server::VoiceServer;
use crate::voice::{VoiceClient, VoiceError};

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

/// The result for a voice whose measurements give `speeds`, one per second (`None` makes no sound
/// in time), and how many it took.
fn waited_for(speeds: &[Option<f64>]) -> (Result<f64, VoiceError>, u64) {
    let seconds = std::cell::Cell::new(0);
    let speed = until_fast_enough(
        || {
            let speed = speeds.get(usize::try_from(seconds.get()).unwrap_or(usize::MAX));
            seconds.set(seconds.get() + 1);
            speed.copied().flatten().ok_or(VoiceError::TooSlow)
        },
        || Duration::from_secs(seconds.get()),
    );
    (speed, seconds.get())
}

#[test]
fn a_busy_computer_gets_time_to_calm_down() {
    // The first call right after the download of the voice, as it was seen.
    let (speed, tries) = waited_for(&[Some(0.77), None, Some(0.95), Some(1.15), Some(2.0)]);
    assert!(speed.is_ok_and(|speed| speed > 1.1));
    assert_eq!(tries, 4);
}

#[test]
fn a_slow_computer_is_told_so_after_a_while() {
    let (speed, tries) = waited_for(&[Some(0.9); 100]);
    assert!(speed.is_ok_and(|speed| speed < 1.0));
    assert_eq!(tries, AGAIN_FOR.as_secs());
    assert!(waited_for(&[]).0.is_ok_and(|speed| speed < 0.1));
}

#[test]
fn a_broken_voice_is_not_waited_for() {
    let mut tries = 0;
    let broken = until_fast_enough(
        || {
            tries += 1;
            Err(VoiceError::NotReady)
        },
        || Duration::ZERO,
    );
    assert!(matches!(broken, Err(VoiceError::NotReady)));
    assert_eq!(tries, 1);
}

#[test]
fn a_voice_that_makes_no_sound_in_time_may_try_again() -> std::io::Result<()> {
    let server = VoiceServer::start_slow("me", 9600, Duration::from_millis(400))?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let held_up = client.with_read_timeout(Duration::from_millis(50));
    assert!(measure(&held_up).is_ok_and(|speed| speed < 0.1));
    let server = VoiceServer::start("me", 48_000)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    assert!(measure_again(&client).is_ok_and(|speed| speed > 1.5));
    assert_eq!(server.requests().len(), 1);
    Ok(())
}
