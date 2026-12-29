//! Keeps the computer awake while agents, Creso Pilot, or the Remote Companion need it (the
//! **Keep computer awake** setting).
//!
//! [`KeepAwakeMode`] decides whether there is a reason to stay awake. While there is one, a
//! [`SleepBlocker`] keeps the system from sleeping on its own, but only on external power. The
//! display may still turn off, and sleep the user asks for (menu, power button, lid) still works.

mod blocker;
mod system;

pub use blocker::SleepBlocker;

use serde::{Deserialize, Serialize};

/// Shown in the system's diagnostics while CresoEdit holds off App Nap on macOS.
pub const NAP_REASON: &str = "Agents work or a phone is paired";

/// When CresoEdit keeps the computer awake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepAwakeMode {
    /// Never.
    Off,
    /// While agents or Creso Pilot work.
    Agents,
    /// While agents or Creso Pilot work, or this CresoEdit serves the Remote Companion.
    #[default]
    AgentsAndRemote,
}

impl KeepAwakeMode {
    /// Whether the Companion alone is a reason to stay awake.
    const fn stays_awake_for_companion(self, companion_serving: bool) -> bool {
        matches!(self, Self::AgentsAndRemote) && companion_serving
    }

    /// Whether the answer of [`Self::keeps_awake`] depends on work, so work must be followed.
    #[must_use]
    pub const fn follows_work(self, companion_serving: bool) -> bool {
        !matches!(self, Self::Off) && !self.stays_awake_for_companion(companion_serving)
    }

    /// Whether there is a reason to stay awake.
    #[must_use]
    pub const fn keeps_awake(self, working: bool, companion_serving: bool) -> bool {
        match self {
            Self::Off => false,
            Self::Agents => working,
            Self::AgentsAndRemote => working || companion_serving,
        }
    }
}

/// Where the computer gets its power from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerSource {
    /// No battery (a desktop computer): always externally powered.
    NoBattery,
    /// Plugged in.
    External,
    /// Running on battery.
    Battery,
}

#[cfg(test)]
mod tests;
