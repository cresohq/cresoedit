//! Linux: sysfs for the power source, D-Bus for the sleep block.

use std::fs;
use std::io;
use std::path::Path;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedFd;

use super::super::PowerSource;
use super::{APP_NAME, REASON};

const POWER_SUPPLIES: &str = "/sys/class/power_supply";

pub(in crate::keep_awake) fn power_source() -> io::Result<PowerSource> {
    read_power_source(Path::new(POWER_SUPPLIES))
}

/// Reads the power supplies in `dir`. Any connected charger counts as external power, also while
/// the battery discharges because the computer needs more than it delivers.
fn read_power_source(dir: &Path) -> io::Result<PowerSource> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(PowerSource::NoBattery),
        Err(err) => return Err(err),
    };
    let mut battery = false;
    let mut discharging = false;
    let mut charger = false;
    let mut online = false;
    for entry in entries {
        let supply = entry?.path();
        let read = |name: &str| fs::read_to_string(supply.join(name)).unwrap_or_default();
        // Batteries of mice, keyboards, and headsets.
        if read("scope").trim() == "Device" {
            continue;
        }
        if read("type").trim() == "Battery" {
            battery = true;
            discharging |= read("status").trim() == "Discharging";
        } else if let Ok(value) = fs::read_to_string(supply.join("online")) {
            charger = true;
            online |= value.trim() != "0";
        }
    }
    Ok(if !battery {
        PowerSource::NoBattery
    } else if online || (!charger && !discharging) {
        PowerSource::External
    } else {
        PowerSource::Battery
    })
}

/// Why no block was taken.
#[derive(Debug, thiserror::Error)]
pub(in crate::keep_awake) enum BlockError {
    #[error("{0}")]
    Bus(#[from] zbus::Error),
    #[error("nothing offers a block for sleep alone (logind has IdleAction={0})")]
    NotOffered(String),
}

/// A held block; dropping it releases it.
pub(in crate::keep_awake) enum SleepBlock {
    /// The desktop's power manager, with the cookie that releases the block.
    Desktop(Proxy<'static>, u32),
    /// The logind inhibitor lock, released when the descriptor closes.
    Logind { _lock: OwnedFd },
}

impl Drop for SleepBlock {
    fn drop(&mut self) {
        if let Self::Desktop(manager, cookie) = self
            && let Err(err) = manager.call::<_, _, ()>("UnInhibit", &*cookie)
        {
            // The power manager also drops the block when the connection closes.
            tracing::debug!(%err, "Could not release the sleep block");
        }
    }
}

/// Desktops with their own power manager (KDE Plasma, Xfce) offer a block for sleep alone.
/// Elsewhere logind is asked. Neither blocks sleep the user asks for.
pub(in crate::keep_awake) fn block_sleep() -> Result<SleepBlock, BlockError> {
    match desktop_block() {
        Ok(block) => Ok(block),
        Err(err) => {
            tracing::debug!(%err, "No power manager to ask; using logind");
            logind_block()
        }
    }
}

fn desktop_block() -> zbus::Result<SleepBlock> {
    let manager = Proxy::new(
        &Connection::session()?,
        "org.freedesktop.PowerManagement",
        "/org/freedesktop/PowerManagement/Inhibit",
        "org.freedesktop.PowerManagement.Inhibit",
    )?;
    let cookie = manager.call("Inhibit", &(APP_NAME, REASON))?;
    Ok(SleepBlock::Desktop(manager, cookie))
}

fn logind_block() -> Result<SleepBlock, BlockError> {
    let logind = Proxy::new(
        &Connection::system()?,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )?;
    let action: String = logind.get_property("IdleAction")?;
    if !sleeps(&action) {
        return Err(BlockError::NotOffered(action));
    }
    let lock = logind.call("Inhibit", &("idle", APP_NAME, REASON, "block"))?;
    Ok(SleepBlock::Logind { _lock: lock })
}

/// Whether logind lets an idle computer sleep with this `IdleAction`.
///
/// Otherwise the lock must not be taken: it would not prevent any sleep, but idle daemons such as
/// `hypridle` skip all their rules while it is held, so the screen would no longer lock.
fn sleeps(idle_action: &str) -> bool {
    matches!(
        idle_action,
        "sleep" | "suspend" | "hibernate" | "hybrid-sleep" | "suspend-then-hibernate"
    )
}

#[cfg(test)]
mod tests;
