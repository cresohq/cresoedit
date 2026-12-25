//! macOS (`PreventUserIdleSystemSleep` assertion) and Windows (`SetThreadExecutionState`).

use keepawake::KeepAwake;

use super::super::PowerSource;
use super::{APP_NAME, REASON};

/// macOS calls every battery discharging while no charger is connected, and none otherwise.
#[cfg(target_os = "macos")]
pub(in crate::keep_awake) fn power_source() -> Result<PowerSource, starship_battery::Error> {
    use starship_battery::{Manager, State};

    let mut source = PowerSource::NoBattery;
    for battery in Manager::new()?.batteries()? {
        if battery?.state() == State::Discharging {
            return Ok(PowerSource::Battery);
        }
        source = PowerSource::External;
    }
    Ok(source)
}

/// Asks for the charger, not for the batteries: a battery may discharge while plugged in, and is
/// no longer called discharging when it is almost empty.
#[cfg(windows)]
pub(in crate::keep_awake) fn power_source() -> windows::core::Result<PowerSource> {
    use windows::System::Power::{BatteryStatus, PowerManager, PowerSupplyStatus};

    if PowerManager::BatteryStatus()? == BatteryStatus::NotPresent {
        return Ok(PowerSource::NoBattery);
    }
    // A charger that delivers too little (`Inadequate`) is external power too.
    Ok(
        if PowerManager::PowerSupplyStatus()? == PowerSupplyStatus::NotPresent {
            PowerSource::Battery
        } else {
            PowerSource::External
        },
    )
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
