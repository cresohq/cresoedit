//! macOS (`PreventUserIdleSystemSleep` assertion) and Windows (`SetThreadExecutionState`).

use keepawake::KeepAwake;
use starship_battery::{Manager, State};

use super::super::PowerSource;
use super::{APP_NAME, REASON};

pub(in crate::keep_awake) fn power_source() -> Result<PowerSource, starship_battery::Error> {
    let mut source = PowerSource::NoBattery;
    for battery in Manager::new()?.batteries()? {
        if battery?.state() == State::Discharging {
            return Ok(PowerSource::Battery);
        }
        source = PowerSource::External;
    }
    Ok(source)
}

/// Blocks only the sleep that follows inactivity: the display may turn off, and sleep the user
/// asks for (`sleep` in `keepawake`) stays allowed.
pub(in crate::keep_awake) fn block_sleep() -> Result<KeepAwake, keepawake::Error> {
    keepawake::Builder::default()
        .display(false)
        .idle(true)
        .sleep(false)
        .reason(REASON)
        .app_name(APP_NAME)
        .app_reverse_domain("dev.creso.edit")
        .create()
}
