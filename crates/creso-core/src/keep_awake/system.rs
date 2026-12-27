//! Asks the operating system for the power source and the sleep block.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", windows))]
mod native;

#[cfg(target_os = "linux")]
pub(super) use linux::{block_sleep, power_source};
#[cfg(any(target_os = "macos", windows))]
pub(super) use native::{block_sleep, power_source};

/// Shown by the system next to the block (`pmset -g assertions`, `systemd-inhibit --list`,
/// `powercfg /requests`).
const REASON: &str = "Agents work or the Remote Companion is on";
const APP_NAME: &str = "CresoEdit";
